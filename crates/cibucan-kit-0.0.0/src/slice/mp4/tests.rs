use alloc::vec;
use alloc::vec::Vec;
use std::io::{self, Cursor, Read, Seek, SeekFrom};

use super::super::{Slice, SliceError, between, mp4 as slice_mp4, open as open_any, places};
use super::{be32, be64, boxed, children, full};

/// One sample as written by a test: its size, how long it lasts, how far after its decoding it is shown, whether a
/// decoder can begin at it.
#[derive(Debug, Clone, Copy)]
struct Made {
    size: u32,
    duration: u32,
    offset: i32,
    sync: bool,
}

/// A track a test writes.
#[derive(Debug, Clone)]
struct Writes {
    picture: bool,
    /// What its handler says it is: `vide`, `soun`, `text`, `tmcd`.
    handler: &'static [u8; 4],
    scale: u32,
    samples: Vec<Made>,
    per_chunk: u32,
    ctts_v1: bool,
    /// An edit list: the movie's time left empty first, then the media time the track begins at.
    edits: Option<(u32, i32)>,
    stss: bool,
    stz2: bool,
    co64: bool,
    descriptions: u32,
}

/// Pictures of 40 ms at timescale 1000, a sync one every `every`.
fn pictures(count: u32, every: u32) -> Writes {
    Writes {
        picture: true,
        handler: b"vide",
        scale: 1000,
        samples: (0..count)
            .map(|index| Made {
                size: 100 + index % 7,
                duration: 40,
                offset: 0,
                sync: index % every == 0,
            })
            .collect(),
        per_chunk: 5,
        ctts_v1: false,
        edits: None,
        stss: true,
        stz2: false,
        co64: false,
        descriptions: 1,
    }
}

/// Sound of 1024 samples at 48 kHz, every one a sync sample.
fn sound(count: u32) -> Writes {
    Writes {
        picture: false,
        handler: b"soun",
        scale: 48_000,
        samples: (0..count)
            .map(|index| Made {
                size: 20 + index % 3,
                duration: 1024,
                offset: 0,
                sync: true,
            })
            .collect(),
        per_chunk: 10,
        ctts_v1: false,
        edits: None,
        stss: false,
        stz2: false,
        co64: false,
        descriptions: 1,
    }
}

/// A sample's bytes: its track and number first, so where it went can be checked.
fn content(track: usize, index: u32, size: u32) -> Vec<u8> {
    let mut bytes = vec![0xAA; size as usize];
    bytes[0] = track as u8 + 1;
    bytes[1..4].copy_from_slice(&index.to_be_bytes()[1..]);
    bytes
}

fn table(entries: &[Vec<u8>]) -> Vec<u8> {
    let mut body = (entries.len() as u32).to_be_bytes().to_vec();
    for entry in entries {
        body.extend_from_slice(entry);
    }
    body
}

fn words(values: &[u32]) -> Vec<u8> {
    values
        .iter()
        .flat_map(|value| value.to_be_bytes())
        .collect()
}

fn trak(at: usize, track: &Writes, chunks: &[u64]) -> Vec<u8> {
    let id = at as u32 + 1;
    let total: u32 = track.samples.iter().map(|sample| sample.duration).sum();
    let mut tkhd = words(&[0, 0, id, 0, total, 0, 0, 0, 0]);
    tkhd.extend_from_slice(&[0; 36]);
    tkhd.extend(words(&[640 << 16, 360 << 16]));
    let mut mdhd = words(&[0, 0, track.scale, total]);
    mdhd.extend_from_slice(&[0x55, 0xC4, 0, 0]);
    let mut hdlr = words(&[0]);
    hdlr.extend_from_slice(track.handler);
    hdlr.extend_from_slice(&[0; 13]);
    let entries: Vec<Vec<u8>> = (0..track.descriptions)
        .map(|number| {
            boxed(
                if track.picture { b"avc1" } else { b"mp4a" },
                &[number as u8; 16],
            )
        })
        .collect();
    let mut stbl = full(b"stsd", 0, 0, &table(&entries));
    let times: Vec<Vec<u8>> = track
        .samples
        .iter()
        .map(|sample| words(&[1, sample.duration]))
        .collect();
    stbl.extend(full(b"stts", 0, 0, &table(&times)));
    if track.samples.iter().any(|sample| sample.offset != 0) {
        let offsets: Vec<Vec<u8>> = track
            .samples
            .iter()
            .map(|sample| words(&[1, sample.offset as u32]))
            .collect();
        stbl.extend(full(b"ctts", u8::from(track.ctts_v1), 0, &table(&offsets)));
    }
    if track.stss {
        let syncs: Vec<Vec<u8>> = (0..track.samples.len() as u32)
            .filter(|index| track.samples[*index as usize].sync)
            .map(|index| words(&[index + 1]))
            .collect();
        stbl.extend(full(b"stss", 0, 0, &table(&syncs)));
    }
    let described: Vec<Vec<u8>> = (0..chunks.len() as u32)
        .filter(|chunk| track.descriptions > 1 || *chunk == 0)
        .map(|chunk| words(&[chunk + 1, track.per_chunk, chunk % track.descriptions + 1]))
        .collect();
    stbl.extend(full(b"stsc", 0, 0, &table(&described)));
    if track.stz2 {
        let mut body = words(&[16, track.samples.len() as u32]);
        for sample in &track.samples {
            body.extend_from_slice(&(sample.size as u16).to_be_bytes());
        }
        stbl.extend(full(b"stz2", 0, 0, &body));
    } else {
        let mut body = words(&[0]);
        let sizes: Vec<Vec<u8>> = track
            .samples
            .iter()
            .map(|sample| words(&[sample.size]))
            .collect();
        body.extend(table(&sizes));
        stbl.extend(full(b"stsz", 0, 0, &body));
    }
    if track.co64 {
        let places: Vec<Vec<u8>> = chunks
            .iter()
            .map(|place| place.to_be_bytes().to_vec())
            .collect();
        stbl.extend(full(b"co64", 0, 0, &table(&places)));
    } else {
        let places: Vec<Vec<u8>> = chunks.iter().map(|place| words(&[*place as u32])).collect();
        stbl.extend(full(b"stco", 0, 0, &table(&places)));
    }
    let mut minf = full(b"vmhd", 0, 1, &[0; 8]);
    minf.extend(boxed(b"stbl", &stbl));
    let mut mdia = full(b"mdhd", 0, 0, &mdhd);
    mdia.extend(full(b"hdlr", 0, 0, &hdlr));
    mdia.extend(boxed(b"minf", &minf));
    let mut body = full(b"tkhd", 0, 3, &tkhd);
    if let Some((empty, media)) = track.edits {
        let mut edits = Vec::new();
        if empty > 0 {
            edits.push(words(&[empty, u32::MAX, 1 << 16]));
        }
        edits.push(words(&[total, media as u32, 1 << 16]));
        body.extend(boxed(b"edts", &full(b"elst", 0, 0, &table(&edits))));
    }
    body.extend(boxed(b"mdia", &mdia));
    boxed(b"trak", &body)
}

/// A plain MP4 of `tracks`, chunks of each in turn, its `moov` first or last.
fn mp4(tracks: &[Writes], moov_first: bool) -> Vec<u8> {
    let ftyp = boxed(b"ftyp", b"isom\0\0\x02\0isomiso2mp41");
    let chunks_of =
        |track: &Writes| (track.samples.len() as u32).div_ceil(track.per_chunk) as usize;
    let most = tracks.iter().map(chunks_of).max().unwrap_or(0);
    let moov = |places: &[Vec<u64>]| {
        let mut body = full(b"mvhd", 0, 0, &{
            let mut header = words(&[0, 0, 1000, 0, 1 << 16]);
            header.extend_from_slice(&[0; 76]);
            header.extend(words(&[tracks.len() as u32 + 1]));
            header
        });
        for (at, track) in tracks.iter().enumerate() {
            body.extend(trak(at, track, &places[at]));
        }
        boxed(b"moov", &body)
    };
    let blank: Vec<Vec<u64>> = tracks
        .iter()
        .map(|track| vec![0; chunks_of(track)])
        .collect();
    let moov_size = moov(&blank).len() as u64;
    let data_at = ftyp.len() as u64 + if moov_first { moov_size } else { 0 } + 16;
    let mut data = Vec::new();
    let mut places: Vec<Vec<u64>> = tracks.iter().map(|_| Vec::new()).collect();
    for chunk in 0..most {
        for (at, track) in tracks.iter().enumerate() {
            let from = chunk as u32 * track.per_chunk;
            if from as usize >= track.samples.len() {
                continue;
            }
            places[at].push(data_at + data.len() as u64);
            let to = (from + track.per_chunk).min(track.samples.len() as u32);
            for index in from..to {
                data.extend(content(at, index, track.samples[index as usize].size));
            }
        }
    }
    let mut mdat = words(&[1]);
    mdat.extend_from_slice(b"mdat");
    mdat.extend_from_slice(&(data.len() as u64 + 16).to_be_bytes());
    mdat.extend(data);
    let moov = moov(&places);
    let mut file = ftyp;
    if moov_first {
        file.extend(moov);
        file.extend(mdat);
    } else {
        file.extend(mdat);
        file.extend(moov);
    }
    file
}

/// A sample read back from the fragments: its track, decoding and showing times, whether a sync sample, its
/// description and what its bytes say it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Got {
    track: u32,
    dts: u64,
    pts: i64,
    sync: bool,
    description: u32,
    index: u32,
    duration: u32,
}

/// The samples of a fragmented MP4, in the order they are stored, and each fragment's span of decoding time in
/// milliseconds, first to last sample.
fn fragments(bytes: &[u8], scales: &[u32]) -> (Vec<Got>, Vec<(u64, u64)>) {
    let tops = children(bytes, 0..bytes.len());
    assert_eq!(&tops[0].kind, b"ftyp");
    assert_eq!(&tops[1].kind, b"moov");
    let moov = &tops[1];
    assert!(
        children(bytes, moov.body.clone())
            .iter()
            .any(|inner| &inner.kind == b"mvex")
    );
    let mut samples = Vec::new();
    let mut spans = Vec::new();
    for moof in tops.iter().filter(|top| &top.kind == b"moof") {
        let mut span: Option<(u64, u64)> = None;
        for traf in children(bytes, moof.body.clone())
            .iter()
            .filter(|inner| &inner.kind == b"traf")
        {
            let inner = children(bytes, traf.body.clone());
            let tfhd = inner
                .iter()
                .find(|inner| &inner.kind == b"tfhd")
                .expect("tfhd");
            let track = be32(bytes, tfhd.body.start + 4).expect("id");
            let description = be32(bytes, tfhd.body.start + 8).expect("description");
            let tfdt = inner
                .iter()
                .find(|inner| &inner.kind == b"tfdt")
                .expect("tfdt");
            let mut dts = be64(bytes, tfdt.body.start + 4).expect("time");
            let trun = inner
                .iter()
                .find(|inner| &inner.kind == b"trun")
                .expect("trun");
            let count = be32(bytes, trun.body.start + 4).expect("count");
            let mut data =
                moof.whole.start + be32(bytes, trun.body.start + 8).expect("offset") as usize;
            let scale = u64::from(scales[track as usize - 1]);
            for entry in 0..count as usize {
                let at = trun.body.start + 12 + entry * 16;
                let duration = be32(bytes, at).expect("duration");
                let size = be32(bytes, at + 4).expect("size") as usize;
                let flags = be32(bytes, at + 8).expect("flags");
                let offset = be32(bytes, at + 12).expect("offset") as i32;
                assert_eq!(
                    bytes[data], track as u8,
                    "a sample's bytes are of its track"
                );
                let index =
                    u32::from_be_bytes([0, bytes[data + 1], bytes[data + 2], bytes[data + 3]]);
                samples.push(Got {
                    track,
                    dts,
                    pts: dts as i64 + i64::from(offset),
                    sync: flags & 0x0001_0000 == 0,
                    description,
                    index,
                    duration,
                });
                let ms = dts * 1000 / scale;
                span = Some(span.map_or((ms, ms), |(first, last)| (first.min(ms), last.max(ms))));
                data += size;
                dts += u64::from(duration);
            }
        }
        spans.extend(span);
    }
    (samples, spans)
}

fn sliced(file: Vec<u8>, at_ms: u64) -> (u64, Vec<u8>) {
    let mut slice: Slice<Cursor<Vec<u8>>> = slice_mp4(Cursor::new(file), at_ms).expect("sliced");
    let mut bytes = Vec::new();
    slice.read_to_end(&mut bytes).expect("read");
    (slice.begins_at_ms(), bytes)
}

fn of(samples: &[Got], track: u32) -> Vec<Got> {
    samples
        .iter()
        .copied()
        .filter(|sample| sample.track == track)
        .collect()
}

#[test]
fn at_0_every_sample_comes_out_on_its_own_time() {
    let file = mp4(&[pictures(100, 25), sound(190)], true);
    let (begins, bytes) = sliced(file, 0);
    assert_eq!(begins, 0);
    let (samples, spans) = fragments(&bytes, &[1000, 48_000]);
    let picture = of(&samples, 1);
    assert_eq!(picture.len(), 100);
    assert!(
        picture
            .iter()
            .enumerate()
            .all(|(at, sample)| sample.index == at as u32
                && sample.dts == at as u64 * 40
                && sample.sync == (at % 25 == 0))
    );
    assert_eq!(of(&samples, 2).len(), 190);
    // Fragments of two seconds: each spans less than that.
    assert!(spans.len() >= 2, "{spans:?}");
    assert!(
        spans.iter().all(|(first, last)| last - first < 2000),
        "{spans:?}"
    );
}

#[test]
fn in_the_middle_it_begins_at_the_last_sync_picture_and_the_sound_with_it() {
    let file = mp4(&[pictures(250, 25), sound(470)], true);
    let (begins, bytes) = sliced(file, 4_500);
    assert_eq!(begins, 4_000);
    let (samples, _) = fragments(&bytes, &[1000, 48_000]);
    let picture = of(&samples, 1);
    assert_eq!(picture[0].index, 100);
    assert!(picture[0].sync);
    assert_eq!(picture[0].dts, 4_000);
    assert_eq!(picture.len(), 150);
    // The sound from its sample shown at or before the picture: within one sample of it.
    let sound = of(&samples, 2);
    let first = sound[0].dts as i64 * 1000 / 48_000;
    assert!((3_978..=4_000).contains(&first), "{first}");
    assert_eq!(sound.last().map(|sample| sample.index), Some(469));
    // Stored by time: no sample of a later fragment comes before an earlier one's.
    let mut last_fragment_end = 0;
    for sample in &picture {
        assert!(sample.dts >= last_fragment_end);
        last_fragment_end = sample.dts;
    }
}

#[test]
fn between_two_times_every_sample_up_to_the_second_is_there_and_little_more() {
    let plain = mp4(&[pictures(500, 25), sound(940)], true);
    let (_, fragmented) = sliced(plain.clone(), 0);
    for file in [plain, fragmented] {
        let whole = sliced(file.clone(), 4_500).1;
        let mut slice = between(Cursor::new(file.clone()), 4_500, 9_000).expect("sliced");
        assert_eq!(slice.begins_at_ms(), 4_000);
        let mut bytes = Vec::new();
        slice.read_to_end(&mut bytes).expect("read");
        assert!(whole.starts_with(&bytes) && bytes.len() < whole.len());
        let (samples, _) = fragments(&bytes, &[1000, 48_000]);
        for (track, scale) in [(1, 1_000), (2, 48_000)] {
            let last = of(&samples, track).last().expect("samples").dts * 1_000 / scale;
            assert!((8_960..11_100).contains(&last), "track {track}: {last}");
        }
        // Past the end it is the whole of it, and before its beginning one fragment at least.
        let mut rest = between(Cursor::new(file.clone()), 4_500, 60_000).expect("sliced");
        let mut bytes = Vec::new();
        rest.read_to_end(&mut bytes).expect("read");
        assert_eq!(bytes, whole);
        let mut one = between(Cursor::new(file), 4_500, 0).expect("sliced");
        let mut bytes = Vec::new();
        one.read_to_end(&mut bytes).expect("read");
        let (samples, _) = fragments(&bytes, &[1000, 48_000]);
        assert!(!of(&samples, 1).is_empty());
    }
}

#[test]
fn past_the_end_and_at_the_end_it_begins_at_the_last_sync_picture() {
    let file = mp4(&[pictures(100, 25), sound(190)], true);
    for at in [3_960, 60_000] {
        let (begins, bytes) = sliced(file.clone(), at);
        assert_eq!(begins, 3_000, "at {at}");
        let (samples, _) = fragments(&bytes, &[1000, 48_000]);
        assert_eq!(of(&samples, 1).len(), 25);
    }
}

#[test]
fn moov_last_gives_what_moov_first_gives() {
    let tracks = [pictures(100, 25), sound(190)];
    let (first_begins, first) = sliced(mp4(&tracks, true), 2_100);
    let (last_begins, last) = sliced(mp4(&tracks, false), 2_100);
    assert_eq!(first_begins, last_begins);
    assert_eq!(
        fragments(&first, &[1000, 48_000]).0,
        fragments(&last, &[1000, 48_000]).0
    );
}

#[test]
fn sound_alone_begins_at_its_sample_at_or_before_the_time() {
    let (begins, bytes) = sliced(mp4(&[sound(470)], true), 5_000);
    // 5 s is sample 234.375 of 1024 at 48 kHz: sample 234 begins at 4992 ms.
    assert_eq!(begins, 4_992);
    let (samples, _) = fragments(&bytes, &[48_000]);
    assert_eq!(samples[0].index, 234);
}

#[test]
fn b_pictures_are_shown_after_their_decoding_and_the_slice_begins_where_one_is_shown() {
    // A sync picture shown 80 after its decoding, the others 120 or 40 after; the edit list takes 80 off them all.
    let mut track = pictures(100, 25);
    for (at, sample) in track.samples.iter_mut().enumerate() {
        sample.offset = match (at % 25, at % 2) {
            (0, _) => 80,
            (_, 1) => 120,
            _ => 40,
        };
    }
    track.edits = Some((0, 80));
    for ctts_v1 in [false, true] {
        track.ctts_v1 = ctts_v1;
        let (begins, bytes) = sliced(mp4(&[track.clone()], true), 2_500);
        assert_eq!(begins, 2_000, "version {}", u8::from(ctts_v1));
        let (samples, _) = fragments(&bytes, &[1000]);
        assert_eq!(samples[0].index, 50);
        // Shown at 2000 + 80 - 80, and decoded 80 before.
        assert_eq!((samples[0].dts, samples[0].pts), (1_920, 2_000));
        assert_eq!((samples[1].dts, samples[1].pts), (1_960, 2_080));
        // From 0, what is decoded before it is decoded at its first ticks, and shown when it was.
        let (begins, bytes) = sliced(mp4(&[track.clone()], true), 0);
        assert_eq!(begins, 0);
        let (samples, _) = fragments(&bytes, &[1000]);
        let first: Vec<(u64, i64)> = (samples[..5].iter())
            .map(|sample| (sample.dts, sample.pts))
            .collect();
        assert_eq!(first, [(0, 0), (1, 80), (2, 40), (40, 160), (80, 120)]);
    }
}

#[test]
fn a_picture_its_tables_show_before_it_is_decoded_is_decoded_early_enough() {
    // Offsets below zero instead of an edit list: the times shown are the same.
    let mut track = pictures(100, 25);
    for (at, sample) in track.samples.iter_mut().enumerate() {
        sample.offset = match (at % 25, at % 2) {
            (0, _) => 0,
            (_, 1) => 40,
            _ => -40,
        };
    }
    track.ctts_v1 = true;
    let (begins, bytes) = sliced(mp4(&[track], true), 2_500);
    assert_eq!(begins, 2_000);
    let (samples, _) = fragments(&bytes, &[1000]);
    let first: Vec<(u64, i64)> = (samples[..3].iter())
        .map(|sample| (sample.dts, sample.pts))
        .collect();
    assert_eq!(first, [(1_960, 2_000), (2_000, 2_080), (2_040, 2_040)]);
    assert!(samples.iter().all(|sample| sample.pts >= sample.dts as i64));
}

#[test]
fn an_empty_edit_moves_the_track_later() {
    let mut track = sound(470);
    track.edits = Some((500, 0));
    let mut picture = pictures(250, 25);
    picture.edits = Some((0, 0));
    let (begins, bytes) = sliced(mp4(&[picture, track], true), 0);
    assert_eq!(begins, 0);
    let (samples, _) = fragments(&bytes, &[1000, 48_000]);
    let sound = of(&samples, 2);
    assert_eq!(sound[0].dts, 24_000, "half a second at 48 kHz");
}

#[test]
fn a_picture_that_begins_after_the_sound_is_where_the_slice_says_it_begins() {
    let mut picture = pictures(250, 25);
    picture.edits = Some((500, 0));
    let (begins, bytes) = sliced(mp4(&[picture, sound(470)], true), 0);
    assert_eq!(begins, 500);
    let (samples, _) = fragments(&bytes, &[1000, 48_000]);
    assert_eq!(of(&samples, 2)[0].dts, 0, "the sound before it is there");
}

#[test]
fn two_sound_tracks_come_out_in_step() {
    let (begins, bytes) = sliced(
        mp4(&[pictures(250, 25), sound(470), sound(470)], false),
        6_100,
    );
    assert_eq!(begins, 6_000);
    let (samples, _) = fragments(&bytes, &[1000, 48_000, 48_000]);
    let (second, third) = (of(&samples, 2), of(&samples, 3));
    assert_eq!(second.len(), third.len());
    assert_eq!(second[0].dts, third[0].dts);
}

#[test]
fn every_way_of_writing_the_tables_is_read() {
    let mut picture = pictures(100, 25);
    picture.stz2 = true;
    picture.co64 = true;
    picture.descriptions = 2;
    let mut every = sound(190);
    every.stss = false;
    every.descriptions = 3;
    let (begins, bytes) = sliced(mp4(&[picture, every], true), 1_000);
    assert_eq!(begins, 1_000);
    let (samples, _) = fragments(&bytes, &[1000, 48_000]);
    let pictures = of(&samples, 1);
    assert_eq!(pictures.len(), 75);
    // Chunks of five alternate between two descriptions, and a run of a fragment holds one.
    assert!(
        pictures
            .iter()
            .all(|sample| sample.description == (sample.index / 5) % 2 + 1)
    );
    assert!(
        of(&samples, 2)
            .iter()
            .all(|sample| sample.description == (sample.index / 10) % 3 + 1)
    );
}

#[test]
fn a_picture_track_without_sync_table_is_all_sync() {
    let mut picture = pictures(100, 25);
    picture.stss = false;
    let (begins, _) = sliced(mp4(&[picture], true), 1_234);
    assert_eq!(begins, 1_200);
}

#[test]
fn what_the_tables_say_is_bounded() {
    // A chunk past the end of the file.
    let mut file = mp4(&[pictures(100, 25)], true);
    let stco = file
        .windows(4)
        .position(|kind| kind == b"stco")
        .expect("stco");
    file[stco + 12..stco + 16].copy_from_slice(&u32::MAX.to_be_bytes());
    let failed = slice_mp4(Cursor::new(file), 0).err();
    assert!(
        matches!(&failed, Some(SliceError::NotMp4(why)) if why.contains("past the end")),
        "{failed:?}"
    );
    // A table that counts more than its box holds.
    let mut file = mp4(&[pictures(100, 25)], true);
    let stsz = file
        .windows(4)
        .position(|kind| kind == b"stsz")
        .expect("stsz");
    file[stsz + 12..stsz + 16].copy_from_slice(&u32::MAX.to_be_bytes());
    assert!(matches!(
        slice_mp4(Cursor::new(file), 0),
        Err(SliceError::NotMp4(_))
    ));
    // A box longer than the file.
    let mut file = mp4(&[pictures(100, 25)], true);
    let moov = file
        .windows(4)
        .position(|kind| kind == b"moov")
        .expect("moov");
    file[moov - 4..moov].copy_from_slice(&u32::MAX.to_be_bytes());
    assert!(matches!(
        slice_mp4(Cursor::new(file), 0),
        Err(SliceError::NotMp4(_))
    ));
    // No `moov`.
    let file = boxed(b"ftyp", b"isom\0\0\0\0");
    assert!(matches!(
        slice_mp4(Cursor::new(file), 0),
        Err(SliceError::NotMp4(_))
    ));
}

#[test]
fn a_fragmented_mp4_is_copied_from_the_fragment_at_or_before_the_time() {
    let (_, whole) = sliced(mp4(&[pictures(250, 25), sound(470)], true), 0);
    let mut slice = open_any(Cursor::new(whole.clone()), 4_500).expect("sliced");
    let mut bytes = Vec::new();
    slice.read_to_end(&mut bytes).expect("read");
    assert_eq!(slice.begins_at_ms(), 4_000);
    let (samples, _) = fragments(&bytes, &[1000, 48_000]);
    assert_eq!(samples[0].index, 100);
    assert!(bytes.len() < whole.len());
}

/// A file of `head`, then nothing but zeros up to `length`: a long film's tables without its pictures.
struct Sparse {
    head: Vec<u8>,
    length: u64,
    at: u64,
    /// The bytes read of it, and in how many reads.
    read: alloc::rc::Rc<core::cell::Cell<(u64, u64)>>,
}

impl Read for Sparse {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let left = self.length.saturating_sub(self.at);
        let count = (buffer.len() as u64).min(left) as usize;
        for (place, byte) in buffer[..count].iter_mut().enumerate() {
            *byte = self
                .head
                .get(self.at as usize + place)
                .copied()
                .unwrap_or(0);
        }
        self.at += count as u64;
        let (bytes, reads) = self.read.get();
        self.read.set((bytes + count as u64, reads + 1));
        Ok(count)
    }
}

impl Seek for Sparse {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        self.at = match to {
            SeekFrom::Start(at) => at,
            SeekFrom::End(back) => self.length.saturating_add_signed(back),
            SeekFrom::Current(by) => self.at.saturating_add_signed(by),
        };
        Ok(self.at)
    }
}

#[test]
fn three_hours_open_by_their_tables_read_once_and_the_first_fragment() {
    // 3 h of pictures at 25 a second, a sync one every 2 s, and of sound at 48 kHz: the tables only.
    let mut picture = pictures(270_000, 50);
    picture.per_chunk = 25;
    let mut every = sound(506_250);
    every.per_chunk = 47;
    let file = mp4(&[picture, every], true);
    let moov = file
        .windows(4)
        .position(|kind| kind == b"mdat")
        .expect("mdat")
        - 4;
    let length = file.len() as u64;
    let read = alloc::rc::Rc::default();
    let mut slice = slice_mp4(
        Sparse {
            head: file[..moov + 16].to_vec(),
            length,
            at: 0,
            read: alloc::rc::Rc::clone(&read),
        },
        2 * 3_600_000,
    )
    .expect("sliced");
    let mut first = vec![0u8; 1 << 16];
    slice.read_exact(&mut first).expect("read");
    assert_eq!(slice.begins_at_ms(), 7_200_000);
    // The media before the time is not read: the tables, once, and less than a mebibyte of samples and headers;
    // and those chunk by chunk, not sample by sample (a thousand are given here).
    let (bytes, reads) = read.get();
    assert!(
        bytes < moov as u64 + (1 << 20) && reads < 200,
        "{bytes} bytes in {reads} reads, the tables being {moov}"
    );
}

/// A session that copies, and fails once so much of its output has been read.
struct Failing {
    inner: cibucan_media::testing::mocks::Copying,
    read: usize,
    after: usize,
}

impl cibucan_media::Session for Failing {
    fn poll(&mut self, interest: u32, timeout_ms: u32) -> Result<u32, ProviderError> {
        if self.read >= self.after {
            return Err(cibucan_media::error::gone("the device stopped"));
        }
        self.inner.poll(interest, timeout_ms)
    }
    fn read(&mut self, dst: &mut [u8]) -> Result<i64, ProviderError> {
        let room = (self.after - self.read).min(dst.len());
        let got = self.inner.read(&mut dst[..room])?;
        self.read += got as usize;
        Ok(got)
    }
    fn write(&mut self, src: &[u8]) -> Result<i64, ProviderError> {
        self.inner.write(src)
    }
    fn end_input(&mut self) -> Result<(), ProviderError> {
        self.inner.end_input()
    }
    fn info(&mut self) -> Result<cibucan_media::SessionInfo, ProviderError> {
        self.inner.info()
    }
    fn close(&mut self) -> Result<(), ProviderError> {
        self.inner.close()
    }
}

use cibucan_media::guatiao::library::{Object, ProviderError};

#[test]
fn a_fallback_given_an_mp4_again_from_the_time_it_asks_loses_nothing() {
    use cibucan_media::{Session, readiness};
    const MP4: &str = "video/mp4";
    let file = mp4(&[pictures(250, 25), sound(470)], false);
    let (_, input) = sliced(file.clone(), 0);
    let copying = || {
        cibucan_media::testing::mocks::Copying::new(
            cibucan_media::models::Media {
                format: MP4.into(),
                ..cibucan_media::models::Media::default()
            },
            None,
            64 << 20,
        )
    };
    // Two thirds of the way: after whole fragments were handed on.
    let after = input.len() * 2 / 3;
    let mut session = crate::Fallback::open(
        vec!["gpu".into(), "software".into()],
        MP4,
        true,
        alloc::boxed::Box::new(
            move |candidate: &str,
                  _at: Option<u64>|
                  -> Result<Object<dyn Session>, ProviderError> {
                Ok(match candidate {
                    "gpu" => Failing {
                        inner: copying(),
                        read: 0,
                        after,
                    }
                    .into_object(),
                    _ => copying().into_object(),
                })
            },
        ),
        alloc::boxed::Box::new(|_: &str, _: &str| {}),
    )
    .expect("one opens");
    let mut output = Vec::new();
    let mut buffer = vec![0u8; 4096];
    let mut asked = None;
    assert_eq!(session.write(&input).expect("taken") as usize, input.len());
    session.end_input().expect("ended");
    for _ in 0..100_000 {
        let ready = session.poll(readiness::READABLE, 10).expect("polls");
        if ready & readiness::AGAIN != 0 {
            let again = session.info().expect("info").again.expect("where from");
            let (begins_at, rest) = sliced(file.clone(), again.start);
            assert!(begins_at <= again.start);
            session.again(begins_at).expect("goes on");
            asked = Some(again.start);
            assert_eq!(session.write(&rest).expect("taken") as usize, rest.len());
            session.end_input().expect("ended");
            continue;
        }
        if ready & readiness::READABLE != 0 {
            let got = session.read(&mut buffer).expect("read") as usize;
            output.extend_from_slice(&buffer[..got]);
        } else if ready & readiness::ENDED != 0 {
            break;
        }
    }
    let asked = asked.expect("it asked for its input again");
    assert!(asked > 0, "{asked}");
    // Every picture once and in order: nothing lost and nothing twice.
    let (samples, _) = fragments(&output, &[1000, 48_000]);
    let pictures: Vec<u32> = of(&samples, 1).iter().map(|sample| sample.index).collect();
    assert_eq!(pictures, (0..250).collect::<Vec<u32>>());
}

/// The `trun` sample counts of each `moof` of a fragmented MP4, in order.
fn counts_per_fragment(bytes: &[u8]) -> Vec<u32> {
    children(bytes, 0..bytes.len())
        .iter()
        .filter(|top| &top.kind == b"moof")
        .map(|moof| {
            children(bytes, moof.body.clone())
                .iter()
                .filter(|inner| &inner.kind == b"traf")
                .flat_map(|traf| children(bytes, traf.body.clone()))
                .filter(|inner| &inner.kind == b"trun")
                .map(|trun| be32(bytes, trun.body.start + 4).expect("count"))
                .sum()
        })
        .collect()
}

#[test]
fn a_fragment_holds_a_bounded_number_of_samples_however_little_they_last() {
    // 200,000 samples of 4 bytes that last nothing: every one is before the end of the first two seconds.
    let mut picture = pictures(200_000, 200_000);
    for sample in &mut picture.samples {
        sample.size = 4;
        sample.duration = 0;
    }
    picture.per_chunk = 1000;
    let (_, bytes) = sliced(mp4(&[picture], true), 0);
    let counts = counts_per_fragment(&bytes);
    assert!(
        counts.iter().all(|count| *count <= super::FRAGMENT_SAMPLES),
        "{counts:?}"
    );
    assert_eq!(counts.iter().sum::<u32>(), 200_000);
}

#[test]
fn a_track_that_counts_more_samples_than_a_table_could_size_is_refused_at_once() {
    // One sample description; one run of times of 2^32 - 1 samples that last nothing, each of one byte said once for
    // all, in one chunk.
    let mut stbl = full(b"stsd", 0, 0, &table(&[boxed(b"avc1", &[1; 16])]));
    stbl.extend(full(b"stts", 0, 0, &table(&[words(&[u32::MAX, 0])])));
    stbl.extend(full(b"stsc", 0, 0, &table(&[words(&[1, u32::MAX, 1])])));
    stbl.extend(full(b"stsz", 0, 0, &words(&[1, u32::MAX])));
    stbl.extend(full(b"stco", 0, 0, &table(&[words(&[8])])));
    let mut minf = full(b"vmhd", 0, 1, &[0; 8]);
    minf.extend(boxed(b"stbl", &stbl));
    let mut mdia = full(b"mdhd", 0, 0, &words(&[0, 0, 1000, 0, 0]));
    let mut hdlr = words(&[0]);
    hdlr.extend_from_slice(b"vide");
    hdlr.extend_from_slice(&[0; 13]);
    mdia.extend(full(b"hdlr", 0, 0, &hdlr));
    mdia.extend(boxed(b"minf", &minf));
    let mut tkhd = words(&[0, 0, 1, 0, 0, 0, 0, 0, 0]);
    tkhd.extend_from_slice(&[0; 44]);
    let mut trak = full(b"tkhd", 0, 3, &tkhd);
    trak.extend(boxed(b"mdia", &mdia));
    let mut header = words(&[0, 0, 1000, 0, 1 << 16]);
    header.extend_from_slice(&[0; 76]);
    header.extend(words(&[2]));
    let mut moov = full(b"mvhd", 0, 0, &header);
    moov.extend(boxed(b"trak", &trak));
    let mut file = boxed(b"ftyp", b"isom\0\0\x02\0isomiso2mp41");
    file.extend(boxed(b"mdat", &[0; 64]));
    file.extend(boxed(b"moov", &moov));
    let began = std::time::Instant::now();
    let failed = slice_mp4(Cursor::new(file), 60_000).err();
    assert!(
        matches!(&failed, Some(SliceError::NotMp4(why)) if why.contains("more samples")),
        "{failed:?}"
    );
    // Walking them would take minutes.
    assert!(began.elapsed() < core::time::Duration::from_secs(20));
}

/// Chapters of a minute each, from 0, as a track of text at timescale 1000.
fn chapters(count: u32, handler: &'static [u8; 4]) -> Writes {
    Writes {
        handler,
        scale: 1000,
        samples: (0..count)
            .map(|_| Made {
                size: 10,
                duration: 60_000,
                offset: 0,
                sync: true,
            })
            .collect(),
        per_chunk: 1,
        ..sound(0)
    }
}

#[test]
fn a_chapter_shown_when_the_slice_begins_is_written_there_with_what_is_left_of_it() {
    // Three minutes of pictures, a sync one every second; three chapters; a time code, which is left out.
    let tracks = [
        pictures(4_500, 25),
        chapters(3, b"text"),
        chapters(1, b"tmcd"),
    ];
    let (begins, bytes) = sliced(mp4(&tracks, true), 90_000);
    assert_eq!(begins, 90_000);
    let moov = &children(&bytes, 0..bytes.len())[1];
    let traks = children(&bytes, moov.body.clone())
        .iter()
        .filter(|inner| &inner.kind == b"trak")
        .count();
    assert_eq!(traks, 2, "the picture and the chapters, not the time code");
    let (samples, _) = fragments(&bytes, &[1000, 1000, 1000]);
    let text = of(&samples, 2);
    // The second chapter began at a minute: it is written at a minute and a half, lasting what is left of it.
    assert_eq!(
        (text[0].index, text[0].dts, text[0].duration),
        (1, 90_000, 30_000)
    );
    assert_eq!((text[1].index, text[1].dts), (2, 120_000));
    assert_eq!(of(&samples, 1)[0].dts, 90_000);
    assert!(of(&samples, 3).is_empty());
}

#[test]
fn an_mp4_plain_or_in_fragments_is_begun_exactly_at_each_of_its_places() {
    // Pictures of 1001/30000 s with one of a picture's time between decoding and showing, an edit list that takes it
    // back, a sync one every 45: times that no millisecond is exact for.
    let mut picture = pictures(300, 45);
    picture.scale = 30_000;
    for sample in &mut picture.samples {
        sample.duration = 1001;
        sample.offset = 1001;
    }
    picture.edits = Some((0, 1001));
    let plain = mp4(&[picture, sound(480)], false);
    let found = places(Cursor::new(&plain)).expect("places");
    let expected: Vec<u64> = (0..7).map(|n| n * 45 * 1001 * 1000 / 30_000).collect();
    assert_eq!(found.begins_ms, expected);
    let (_, fragmented) = sliced(plain.clone(), 0);
    let within = places(Cursor::new(&fragmented)).expect("places");
    // A fragment begins every two seconds: those whose first picture is a sync one are places.
    assert!(within.begins_ms.contains(&0));
    assert!(within.begins_ms.iter().all(|at| expected.contains(at)));
    for (file, times) in [(plain, found.begins_ms), (fragmented, within.begins_ms)] {
        for at in times {
            assert_eq!(sliced(file.clone(), at).0, at);
        }
    }
}

#[test]
fn sound_alone_has_no_places_since_it_begins_anywhere() {
    let found = places(Cursor::new(mp4(&[sound(100)], true))).expect("places");
    assert!(found.begins_ms.is_empty());
}
