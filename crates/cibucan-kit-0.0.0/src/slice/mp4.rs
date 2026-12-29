//! An MP4 read as a fragmented MP4 from a time on.
//!
//! A plain MP4 says where each sample is in tables of one box, `moov`, which may come first or last. Read as a
//! stream from a time, it becomes: `ftyp`, a `moov` with each track as it is (`tkhd` with its matrix, `mdhd` with its
//! language, every `stsd` entry) and empty tables, and `mvex`; then `moof` and `mdat` pairs made as they are read,
//! about two seconds and a bounded number of bytes each, each track's samples of that time in it. The first is the
//! last sample of the picture a decoder can begin at, at or before the time; each other track begins at its sample
//! that is shown then. An edit list is honoured in the times written, and not carried: an empty edit moves a track's
//! times later, a media time moves them earlier. No sample is written as shown before it is decoded, which readers
//! disagree on in fragments: a track of B pictures is decoded early enough instead, and what would be decoded before
//! zero is decoded a tick apart from zero on.
//!
//! Pictures, sound and text are carried (`vide`, `soun`, `sbtl`, `subt`, `text`, `clcp`); other tracks (a time code,
//! hints, metadata) are left out. A text sample (a chapter, a subtitle) shown when the slice begins may have begun
//! minutes before: it is written at the slice's beginning, lasting what is left of it, so no track's first time is
//! far before the slice's.
//!
//! An MP4 already in fragments is given from the `moof` at or before the time whose picture a decoder can begin at,
//! found by walking the file's boxes, to its end, behind its own `ftyp` and `moov`.
//!
//! Everything the file says is bounded: counts by the bytes of their box, offsets and sizes by the file, the boxes
//! walked by a number. Tables are read where they lie in the `moov` read once; nothing of them is copied.

use alloc::string::{String, ToString};
use alloc::vec::Vec;
use core::ops::Range;
use std::io::{self, Cursor, Read, Seek, SeekFrom};

use super::{SliceError, read_up_to};

/// The most bytes of a `moov`, or of one `moof`, read.
const MOOV_BYTES: u64 = 256 << 20;
/// The most top-level boxes walked.
const BOXES: usize = 1 << 20;
/// How long a fragment made here is, in milliseconds of its tracks' time.
const FRAGMENT_MS: u64 = 2000;
/// The most bytes of samples a fragment made here holds; a fragment that would hold more ends sooner.
const FRAGMENT_BYTES: u64 = 16 << 20;
/// The most samples a fragment holds: samples that last nothing are all before the end of its two seconds.
const FRAGMENT_SAMPLES: u32 = 65_536;
/// The handlers of the tracks a slice carries: pictures, sound, and text of every kind.
const CARRIED: [&[u8; 4]; 6] = [b"vide", b"soun", b"sbtl", b"subt", b"text", b"clcp"];
/// The handlers of text: a sample of one is shown for as long as it lasts.
const TEXT: [&[u8; 4]; 4] = [b"sbtl", b"subt", b"text", b"clcp"];

/// The most samples a track may count: as many as a `moov` at its bound sizes one by one. A track that says more
/// (a size said once for all) is refused, so a walk to a time is bounded.
const TRACK_SAMPLES: u32 = (MOOV_BYTES / 4) as u32;
/// The largest sample taken.
const SAMPLE_BYTES: u32 = 64 << 20;
/// What a box's header is at least.
const HEADER: u64 = 8;

fn bad(why: impl Into<String>) -> SliceError {
    SliceError::NotMp4(why.into())
}

/// One box at the top of the file.
#[derive(Debug, Clone, Copy)]
struct Top {
    kind: [u8; 4],
    start: u64,
    body: u64,
    end: u64,
}

/// Whether `head`, a file's first bytes, begin as an MP4 does: with one of the boxes an MP4 begins with.
pub(super) fn looks_like(head: &[u8]) -> bool {
    head.len() >= 8
        && matches!(
            &head[4..8],
            b"ftyp" | b"moov" | b"mdat" | b"free" | b"skip" | b"wide" | b"styp" | b"sidx"
        )
}

/// Reads the box header at `at`.
fn top_at<R: Read + Seek>(file: &mut R, at: u64, length: u64) -> Result<Top, SliceError> {
    let mut header = [0u8; 16];
    file.seek(SeekFrom::Start(at))?;
    let got = read_up_to(file, &mut header)?;
    if got < 8 {
        return Err(bad("a box is cut off"));
    }
    let size = u64::from(u32::from_be_bytes([
        header[0], header[1], header[2], header[3],
    ]));
    let kind = [header[4], header[5], header[6], header[7]];
    let (size, body) = match size {
        0 => (length - at, at + HEADER),
        1 if got >= 16 => {
            let mut long = [0u8; 8];
            long.copy_from_slice(&header[8..16]);
            (u64::from_be_bytes(long), at + 16)
        }
        1 => return Err(bad("a box is cut off")),
        size => (size, at + HEADER),
    };
    if size < body - at || at.checked_add(size).is_none_or(|end| end > length) {
        return Err(bad(format!(
            "the box `{}` at {at} names bytes past the end",
            String::from_utf8_lossy(&kind)
        )));
    }
    Ok(Top {
        kind,
        start: at,
        body,
        end: at + size,
    })
}

/// The boxes at the top of the file, at most [`BOXES`].
fn walk<R: Read + Seek>(file: &mut R, length: u64) -> Result<Vec<Top>, SliceError> {
    let mut tops = Vec::new();
    let mut at = 0;
    while at < length {
        if tops.len() >= BOXES {
            return Err(bad("more boxes than are read"));
        }
        let top = top_at(file, at, length)?;
        at = top.end;
        tops.push(top);
    }
    Ok(tops)
}

fn read_box<R: Read + Seek>(file: &mut R, top: &Top) -> Result<Vec<u8>, SliceError> {
    let size = top.end - top.start;
    if size > MOOV_BYTES {
        return Err(bad(format!(
            "a `{}` of {size} bytes is more than is read",
            String::from_utf8_lossy(&top.kind)
        )));
    }
    let mut bytes = alloc::vec![0u8; size as usize];
    file.seek(SeekFrom::Start(top.start))?;
    file.read_exact(&mut bytes)?;
    Ok(bytes)
}

/// Reads `range` of the file, if any, onto the end of `made`.
fn read_onto<R: Read + Seek>(
    file: &mut R,
    range: Option<Range<u64>>,
    made: &mut Vec<u8>,
) -> Result<(), SliceError> {
    let Some(range) = range.filter(|range| !range.is_empty()) else {
        return Ok(());
    };
    file.seek(SeekFrom::Start(range.start))?;
    let from = made.len();
    made.resize(from + (range.end - range.start) as usize, 0);
    file.read_exact(&mut made[from..])?;
    Ok(())
}

/// A box inside another, by where it lies in the bytes read.
#[derive(Debug, Clone)]
struct Inner {
    kind: [u8; 4],
    whole: Range<usize>,
    body: Range<usize>,
}

/// The boxes inside `range` of `bytes`, until one does not fit.
fn children(bytes: &[u8], range: Range<usize>) -> Vec<Inner> {
    let mut found = Vec::new();
    let mut at = range.start;
    while at + 8 <= range.end {
        let size = be32(bytes, at).unwrap_or(0) as usize;
        let kind = [bytes[at + 4], bytes[at + 5], bytes[at + 6], bytes[at + 7]];
        let (size, header) = match size {
            0 => (range.end - at, 8),
            1 => match be64(bytes, at + 8).and_then(|long| usize::try_from(long).ok()) {
                Some(long) => (long, 16),
                None => break,
            },
            size => (size, 8),
        };
        if size < header || at.checked_add(size).is_none_or(|end| end > range.end) {
            break;
        }
        found.push(Inner {
            kind,
            whole: at..at + size,
            body: at + header..at + size,
        });
        at += size;
    }
    found
}

fn child(bytes: &[u8], range: Range<usize>, kind: &[u8; 4]) -> Option<Inner> {
    children(bytes, range)
        .into_iter()
        .find(|inner| &inner.kind == kind)
}

fn be16(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(bytes.get(at..at + 2)?.try_into().ok()?))
}

fn be32(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

fn be64(bytes: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_be_bytes(bytes.get(at..at + 8)?.try_into().ok()?))
}

/// A table of a full box: its entries' bytes, each `size` long, after a version, flags and a count (`skip` bytes
/// more before the count). The count is bounded by the box.
#[derive(Debug, Clone)]
struct Table {
    at: usize,
    count: u32,
    size: usize,
}

impl Table {
    fn of(
        bytes: &[u8],
        body: &Range<usize>,
        skip: usize,
        size: usize,
    ) -> Result<Table, SliceError> {
        let count = be32(bytes, body.start + 4 + skip).ok_or_else(|| bad("a table is cut off"))?;
        let at = body.start + 8 + skip;
        let room = body.end.saturating_sub(at);
        if size > 0 && (count as usize) > room / size {
            return Err(bad("a table counts more entries than its box holds"));
        }
        Ok(Table { at, count, size })
    }

    fn entry(&self, bytes: &[u8], index: u32) -> Option<usize> {
        (index < self.count)
            .then(|| {
                (index as usize)
                    .checked_mul(self.size)
                    .and_then(|from| from.checked_add(self.at))
            })
            .flatten()
            .filter(|at| {
                at.checked_add(self.size)
                    .is_some_and(|end| end <= bytes.len())
            })
    }
}

/// How samples' sizes are given.
#[derive(Debug, Clone)]
enum Sizes {
    Same(u32),
    Each { table: Table, bits: u8 },
}

/// A track of a plain MP4.
#[derive(Debug, Clone)]
struct Track {
    id: u32,
    timescale: u32,
    picture: bool,
    /// What its handler says it is: `vide`, `soun`, `text`.
    handler: [u8; 4],
    tkhd: Range<usize>,
    mdhd: Range<usize>,
    hdlr: Range<usize>,
    /// The boxes of `minf` other than `stbl`.
    media_info: Vec<Range<usize>>,
    stsd: Range<usize>,
    stts: Table,
    ctts: Option<Table>,
    stss: Option<Table>,
    stsc: Table,
    sizes: Sizes,
    samples: u32,
    chunks: Table,
    wide: bool,
    /// What the edit list moves the track's times by, in its timescale: later by `delay`, earlier by `shift`.
    delay: u64,
    shift: i64,
    /// How long before its decoding time the earliest of its samples is shown by the tables, in its timescale.
    ahead: i64,
}

fn version(bytes: &[u8], body: &Range<usize>) -> u8 {
    bytes.get(body.start).copied().unwrap_or(0)
}

/// The timescale a movie header counts in.
fn movie_timescale(bytes: &[u8], mvhd: &Range<usize>) -> Option<u32> {
    be32(
        bytes,
        mvhd.start + if version(bytes, mvhd) == 1 { 20 } else { 12 },
    )
}

fn track_of(moov: &[u8], trak: &Inner, movie_scale: u32) -> Result<Option<Track>, SliceError> {
    let Some(tkhd) = child(moov, trak.body.clone(), b"tkhd") else {
        return Err(bad("a track has no header"));
    };
    let id = be32(
        moov,
        tkhd.body.start
            + if version(moov, &tkhd.body) == 1 {
                20
            } else {
                12
            },
    )
    .ok_or_else(|| bad("a track's header is cut off"))?;
    let Some(mdia) = child(moov, trak.body.clone(), b"mdia") else {
        return Ok(None);
    };
    let mdhd = child(moov, mdia.body.clone(), b"mdhd")
        .ok_or_else(|| bad("a track has no media header"))?;
    let timescale = be32(
        moov,
        mdhd.body.start
            + if version(moov, &mdhd.body) == 1 {
                20
            } else {
                12
            },
    )
    .filter(|scale| *scale > 0)
    .ok_or_else(|| bad("a track counts time in nothing"))?;
    let hdlr =
        child(moov, mdia.body.clone(), b"hdlr").ok_or_else(|| bad("a track has no handler"))?;
    let handler: [u8; 4] = moov
        .get(hdlr.body.start + 8..hdlr.body.start + 12)
        .and_then(|kind| kind.try_into().ok())
        .unwrap_or_default();
    let picture = &handler == b"vide";
    let Some(minf) = child(moov, mdia.body.clone(), b"minf") else {
        return Ok(None);
    };
    let Some(stbl) = child(moov, minf.body.clone(), b"stbl") else {
        return Ok(None);
    };
    let media_info = children(moov, minf.body.clone())
        .into_iter()
        .filter(|inner| &inner.kind != b"stbl")
        .map(|inner| inner.whole)
        .collect();
    let table = |kind: &[u8; 4]| child(moov, stbl.body.clone(), kind);
    let stsd = table(b"stsd").ok_or_else(|| bad("a track describes no sample"))?;
    let stts = Table::of(
        moov,
        &table(b"stts")
            .ok_or_else(|| bad("a track has no times"))?
            .body,
        0,
        8,
    )?;
    let ctts = match table(b"ctts") {
        Some(ctts) => Some(Table::of(moov, &ctts.body, 0, 8)?),
        None => None,
    };
    let stss = match table(b"stss") {
        Some(stss) => Some(Table::of(moov, &stss.body, 0, 4)?),
        None => None,
    };
    let stsc = Table::of(
        moov,
        &table(b"stsc")
            .ok_or_else(|| bad("a track has no chunks"))?
            .body,
        0,
        12,
    )?;
    let (sizes, samples) = if let Some(stsz) = table(b"stsz") {
        let same = be32(moov, stsz.body.start + 4).ok_or_else(|| bad("a table is cut off"))?;
        let entries = Table::of(moov, &stsz.body, 4, if same == 0 { 4 } else { 0 })?;
        let samples = entries.count;
        if same == 0 {
            (
                Sizes::Each {
                    table: entries,
                    bits: 32,
                },
                samples,
            )
        } else {
            (Sizes::Same(same), samples)
        }
    } else if let Some(stz2) = table(b"stz2") {
        let bits = moov.get(stz2.body.start + 7).copied().unwrap_or(0);
        if !matches!(bits, 4 | 8 | 16) {
            return Err(bad("sizes of a width that is not 4, 8 or 16 bits"));
        }
        let mut entries = Table::of(moov, &stz2.body, 4, 0)?;
        let room = stz2.body.end.saturating_sub(entries.at);
        if entries.count as usize > room * 8 / bits as usize {
            return Err(bad("a table counts more entries than its box holds"));
        }
        entries.size = 0;
        let samples = entries.count;
        (
            Sizes::Each {
                table: entries,
                bits,
            },
            samples,
        )
    } else {
        return Err(bad("a track gives no sizes"));
    };
    if samples > TRACK_SAMPLES {
        return Err(bad(format!(
            "a track counts {samples} samples: more samples than a table could size, {TRACK_SAMPLES} at most"
        )));
    }
    let (chunks, wide) = match (table(b"stco"), table(b"co64")) {
        (Some(stco), _) => (Table::of(moov, &stco.body, 0, 4)?, false),
        (None, Some(co64)) => (Table::of(moov, &co64.body, 0, 8)?, true),
        (None, None) => return Err(bad("a track has no chunk offsets")),
    };
    let (delay, shift) = match child(moov, trak.body.clone(), b"edts")
        .and_then(|edts| child(moov, edts.body.clone(), b"elst"))
    {
        Some(elst) => edits(moov, &elst.body, movie_scale, timescale)?,
        None => (0, 0),
    };
    let ahead = ctts.as_ref().map_or(0, |table| {
        (0..table.count)
            .filter_map(|index| be32(moov, table.entry(moov, index)? + 4))
            .map(|offset| -i64::from(offset as i32))
            .fold(0, i64::max)
    });
    Ok(Some(Track {
        id,
        timescale,
        picture,
        handler,
        tkhd: tkhd.whole,
        mdhd: mdhd.whole,
        hdlr: hdlr.whole,
        media_info,
        stsd: stsd.whole,
        stts,
        ctts,
        stss,
        stsc,
        sizes,
        samples,
        chunks,
        wide,
        delay,
        shift,
        ahead,
    }))
}

/// What an edit list moves a track by: the empty edits before its first, in the track's timescale, and the media
/// time its first edit begins at.
fn edits(
    bytes: &[u8],
    body: &Range<usize>,
    movie_scale: u32,
    timescale: u32,
) -> Result<(u64, i64), SliceError> {
    let wide = version(bytes, body) == 1;
    let table = Table::of(bytes, body, 0, if wide { 20 } else { 12 })?;
    let mut delay = 0u64;
    for index in 0..table.count {
        let at = table
            .entry(bytes, index)
            .ok_or_else(|| bad("an edit is cut off"))?;
        let (duration, media) = if wide {
            (
                be64(bytes, at).unwrap_or(0),
                be64(bytes, at + 8).unwrap_or(0) as i64,
            )
        } else {
            (
                u64::from(be32(bytes, at).unwrap_or(0)),
                i64::from(be32(bytes, at + 4).unwrap_or(0) as i32),
            )
        };
        if media == -1 {
            let scaled =
                u128::from(duration) * u128::from(timescale) / u128::from(movie_scale.max(1));
            delay = delay.saturating_add(u64::try_from(scaled).unwrap_or(u64::MAX));
            continue;
        }
        return Ok((delay, media.max(0)));
    }
    Ok((delay, 0))
}

/// One sample, as the tables say.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Sample {
    offset: u64,
    size: u32,
    /// Its decoding time in the track's timescale, and how far after it it is shown.
    dts: u64,
    shown: i64,
    duration: u32,
    sync: bool,
    description: u32,
}

/// A walk through a track's samples in order, read from its tables as it goes: each table's next entry, and how
/// many samples the one in force still covers.
#[derive(Debug, Clone, Default)]
struct Walk {
    index: u32,
    stts: u32,
    stts_left: u32,
    duration: u32,
    dts: u64,
    ctts: u32,
    ctts_left: u32,
    shown: i64,
    stss: u32,
    stsc: u32,
    chunk: u32,
    in_chunk: u32,
    description: u32,
    offset: u64,
}

impl Walk {
    /// The next sample of `track`, or `None` after its last.
    fn next(
        &mut self,
        track: &Track,
        moov: &[u8],
        length: u64,
    ) -> Result<Option<Sample>, SliceError> {
        if self.index >= track.samples {
            return Ok(None);
        }
        // Times: a run of samples of one duration at a time; a run of none is passed over.
        while self.stts_left == 0 {
            let Some(at) = track.stts.entry(moov, self.stts) else {
                return Ok(None);
            };
            self.stts += 1;
            self.stts_left = be32(moov, at).unwrap_or(0);
            self.duration = be32(moov, at + 4).unwrap_or(0);
        }
        if let Some(table) = &track.ctts {
            while self.ctts_left == 0 {
                let Some(at) = table.entry(moov, self.ctts) else {
                    // Past its last entry a sample is shown when it is decoded.
                    self.ctts_left = u32::MAX;
                    self.shown = 0;
                    break;
                };
                self.ctts += 1;
                self.ctts_left = be32(moov, at).unwrap_or(0);
                // Writers put offsets before the decoding time in either version of the box.
                self.shown = i64::from(be32(moov, at + 4).unwrap_or(0) as i32);
            }
            self.ctts_left -= 1;
        }
        let sync = match &track.stss {
            None => true,
            Some(table) => {
                let number = self.index + 1;
                let mut sync = false;
                while let Some(at) = table.entry(moov, self.stss) {
                    let marked = be32(moov, at).unwrap_or(u32::MAX);
                    if marked < number {
                        self.stss += 1;
                        continue;
                    }
                    sync = marked == number;
                    break;
                }
                sync
            }
        };
        // Where: chunk by chunk, each with as many samples as the entry of `stsc` it falls under says.
        if self.index == 0 {
            self.load_chunk(track, moov, 0)?;
        }
        while self.in_chunk == 0 {
            self.chunk += 1;
            if self.chunk >= track.chunks.count {
                return Err(bad("a track has more samples than its chunks hold"));
            }
            self.load_chunk(track, moov, self.chunk)?;
        }
        let size = match &track.sizes {
            Sizes::Same(size) => *size,
            Sizes::Each { table, bits: 32 } => table
                .entry(moov, self.index)
                .and_then(|at| be32(moov, at))
                .ok_or_else(|| bad("a size is cut off"))?,
            Sizes::Each { table, bits } => {
                let cut = || bad("a size is cut off");
                let bit = (self.index as usize)
                    .checked_mul(*bits as usize)
                    .ok_or_else(cut)?;
                let at = table.at.checked_add(bit / 8).ok_or_else(cut)?;
                match bits {
                    16 => u32::from(be16(moov, at).ok_or_else(cut)?),
                    8 => u32::from(*moov.get(at).ok_or_else(cut)?),
                    _ => {
                        let byte = *moov.get(at).ok_or_else(cut)?;
                        u32::from(if bit.is_multiple_of(8) {
                            byte >> 4
                        } else {
                            byte & 0xF
                        })
                    }
                }
            }
        };
        if size > SAMPLE_BYTES {
            return Err(bad(format!(
                "a sample of {size} bytes is more than is read"
            )));
        }
        let offset = self.offset;
        if offset
            .checked_add(u64::from(size))
            .is_none_or(|end| end > length)
        {
            return Err(bad("a table names bytes past the end"));
        }
        let sample = Sample {
            offset,
            size,
            dts: self.dts,
            shown: if track.ctts.is_some() { self.shown } else { 0 },
            duration: self.duration,
            sync,
            description: self.description,
        };
        self.offset += u64::from(size);
        self.in_chunk -= 1;
        self.dts = self.dts.saturating_add(u64::from(self.duration));
        self.stts_left -= 1;
        self.index += 1;
        Ok(Some(sample))
    }

    fn load_chunk(&mut self, track: &Track, moov: &[u8], chunk: u32) -> Result<(), SliceError> {
        // The entry of `stsc` this chunk falls under: entries name their first chunk counted from 1.
        while let Some(at) = track.stsc.entry(moov, self.stsc + 1) {
            let first = be32(moov, at).unwrap_or(u32::MAX);
            if first > chunk + 1 {
                break;
            }
            self.stsc += 1;
        }
        let at = track
            .stsc
            .entry(moov, self.stsc)
            .ok_or_else(|| bad("a track has no chunks"))?;
        self.in_chunk = be32(moov, at + 4).unwrap_or(0);
        if self.in_chunk > track.samples {
            return Err(bad("a chunk holds more samples than the track"));
        }
        self.description = be32(moov, at + 8).unwrap_or(1).max(1);
        let place = track
            .chunks
            .entry(moov, chunk)
            .ok_or_else(|| bad("a chunk has no offset"))?;
        self.offset = if track.wide {
            be64(moov, place).unwrap_or(u64::MAX)
        } else {
            u64::from(be32(moov, place).unwrap_or(u32::MAX))
        };
        Ok(())
    }
}

/// Where a sample of `track` is shown, in its timescale, its edits honoured.
fn shown_at(track: &Track, sample: &Sample) -> i64 {
    i64::try_from(sample.dts)
        .unwrap_or(i64::MAX)
        .saturating_add(sample.shown)
        .saturating_sub(track.shift)
        .saturating_add(i64::try_from(track.delay).unwrap_or(i64::MAX))
}

/// `time` in `timescale` as milliseconds, at least 0.
fn millis(time: i64, timescale: u32) -> u64 {
    (i128::from(time.max(0)) * 1000 / i128::from(timescale.max(1))) as u64
}

/// The fragments of a plain MP4, made as they are read.
#[derive(Debug)]
pub(super) struct Fragments<R> {
    file: R,
    length: u64,
    moov: Vec<u8>,
    tracks: Vec<Track>,
    walks: Vec<Walk>,
    /// Each track's next sample, read and not yet written.
    next: Vec<Option<Sample>>,
    /// The decoding time each track's last sample was written with.
    last: Vec<Option<u64>>,
    out: Cursor<Vec<u8>>,
    sequence: u32,
    /// Where the fragment being made ends, in milliseconds of the tracks' written times.
    until_ms: u64,
    /// No fragment is begun once every sample up to this time is written.
    last_ms: Option<u64>,
}

/// `sample` as it is written after one written at `last`: `dts` its decoding time with the track's edits honoured,
/// `shown` how far after it it is shown, never less than 0, and `duration` to the next sample's decoding time.
fn written(track: &Track, sample: &Sample, last: Option<u64>) -> Sample {
    let shown = shown_at(track, sample);
    let exact = shown
        .saturating_sub(sample.shown)
        .saturating_sub(track.ahead);
    // Before zero, where a fragment's time cannot be, and until the times written there are passed.
    let moved = match (u64::try_from(exact), last) {
        (Ok(exact), Some(last)) if exact < last => Some(last.saturating_add(1)),
        (Ok(_), _) => None,
        (Err(_), last) => Some(last.map_or(0, |last| last.saturating_add(1))),
    };
    let dts = moved.unwrap_or(u64::try_from(exact).unwrap_or(0));
    let at = i64::try_from(dts).unwrap_or(i64::MAX);
    let duration = match moved {
        None => sample.duration,
        Some(_) => {
            let ends = exact.saturating_add(i64::from(sample.duration));
            u32::try_from(ends.saturating_sub(at)).unwrap_or(0).max(1)
        }
    };
    Sample {
        dts,
        shown: shown.saturating_sub(at).max(0),
        duration,
        ..*sample
    }
}

/// Whether the first `mdat` of `file` comes before its `moov`, or it has none.
pub(super) fn moov_after_media<R: Read + Seek>(file: &mut R) -> Result<bool, SliceError> {
    let length = file.seek(SeekFrom::End(0))?;
    let tops = walk(file, length)?;
    let moov = tops.iter().position(|top| &top.kind == b"moov");
    let mdat = tops.iter().position(|top| &top.kind == b"mdat");
    Ok(match (moov, mdat) {
        (Some(moov), Some(mdat)) => mdat < moov,
        (None, _) => true,
        (Some(_), None) => false,
    })
}

/// What the boxes at the top of an MP4 say of it: its `moov`, read whole.
struct Movie {
    length: u64,
    tops: Vec<Top>,
    moov: Vec<u8>,
    mvhd: Inner,
    scale: u32,
    traks: Vec<Inner>,
    /// Where `mvex` is: the file is in fragments.
    extends: Option<Inner>,
}

impl Movie {
    fn of<R: Read + Seek>(file: &mut R) -> Result<Movie, SliceError> {
        let length = file.seek(SeekFrom::End(0))?;
        let tops = walk(file, length)?;
        let top = tops
            .iter()
            .find(|top| &top.kind == b"moov")
            .ok_or_else(|| bad("it has no `moov`"))?;
        let moov = read_box(file, top)?;
        let body = (top.body - top.start) as usize..moov.len();
        let mvhd =
            child(&moov, body.clone(), b"mvhd").ok_or_else(|| bad("it has no movie header"))?;
        let scale = movie_timescale(&moov, &mvhd.body).unwrap_or(1000);
        let traks = children(&moov, body.clone())
            .into_iter()
            .filter(|inner| &inner.kind == b"trak")
            .collect();
        let extends = child(&moov, body, b"mvex");
        Ok(Movie {
            length,
            tops,
            moov,
            mvhd,
            scale,
            traks,
            extends,
        })
    }

    /// The tracks a slice carries, by their tables.
    fn tracks(&self) -> Result<Vec<Track>, SliceError> {
        let mut tracks = Vec::new();
        for trak in &self.traks {
            if let Some(track) = track_of(&self.moov, trak, self.scale)?
                && track.samples > 0
                && CARRIED.contains(&&track.handler)
            {
                tracks.push(track);
            }
        }
        if tracks.is_empty() {
            return Err(bad("it has no track with samples"));
        }
        Ok(tracks)
    }

    /// How long it says it is, in milliseconds: the movie's header, or for fragments what `mehd` adds to it.
    fn duration_ms(&self) -> Option<u64> {
        let said = |body: &Range<usize>, short: usize, long: usize| match version(&self.moov, body)
        {
            1 => be64(&self.moov, body.start + long),
            _ => be32(&self.moov, body.start + short)
                .filter(|ticks| *ticks != u32::MAX)
                .map(u64::from),
        };
        let whole = self
            .extends
            .as_ref()
            .and_then(|extends| child(&self.moov, extends.body.clone(), b"mehd"))
            .and_then(|mehd| said(&mehd.body, 4, 4));
        let ticks = whole
            .or_else(|| said(&self.mvhd.body, 16, 24))
            .filter(|ticks| *ticks > 0 && *ticks != u64::MAX)?;
        u64::try_from(u128::from(ticks) * 1000 / u128::from(self.scale.max(1))).ok()
    }
}

/// Where the picture of a plain or fragmented MP4 can be begun, in milliseconds, and how long the file says it is.
pub(super) fn places<R: Read + Seek>(file: &mut R) -> Result<super::Places, SliceError> {
    let movie = Movie::of(file)?;
    let duration_ms = movie.duration_ms();
    let mut begins_ms = Vec::new();
    if movie.extends.is_some() {
        let leader = Leader::of(&movie)?;
        if leader.picture {
            for top in movie.tops.iter().filter(|top| &top.kind == b"moof") {
                if let Some((shown, true)) = leader.begins(&read_box(file, top)?) {
                    begins_ms.push(millis(shown, leader.scale));
                }
            }
        }
    } else if let Some(track) = movie.tracks()?.iter().find(|track| track.picture) {
        let mut walk = Walk::default();
        while let Some(sample) = walk.next(track, &movie.moov, movie.length)? {
            if sample.sync {
                begins_ms.push(millis(shown_at(track, &sample), track.timescale));
            }
        }
    }
    Ok(super::Places {
        duration_ms,
        begins_ms,
    })
}

/// Opens a plain or fragmented MP4 `file` as a fragmented one from `at_ms`.
pub(super) fn open<R: Read + Seek>(
    mut file: R,
    at_ms: u64,
    last_ms: Option<u64>,
) -> Result<(u64, super::Body<R>), SliceError> {
    let movie = Movie::of(&mut file)?;
    let mut prologue = match movie.tops.iter().find(|top| &top.kind == b"ftyp") {
        Some(ftyp) => read_box(&mut file, ftyp)?,
        None => Vec::new(),
    };
    if movie.extends.is_some() {
        return fragmented(file, &movie, prologue, at_ms, last_ms);
    }
    let tracks = movie.tracks()?;
    let Movie {
        length,
        moov: moov_bytes,
        mvhd,
        ..
    } = movie;
    // The picture leads: its last sample a decoder can begin at, shown at or before the time.
    let leader = tracks.iter().position(|track| track.picture).unwrap_or(0);
    let mut walks = alloc::vec![Walk::default(); tracks.len()];
    let begin = {
        let track = &tracks[leader];
        // Compared in milliseconds: a time said in them is of the sample it was read from, whatever its timescale.
        let by_then = |sample: &Sample| millis(shown_at(track, sample), track.timescale) <= at_ms;
        let mut walk = Walk::default();
        let mut chosen: Option<(Walk, Sample)> = None;
        loop {
            let before = walk.clone();
            let Some(sample) = walk.next(track, &moov_bytes, length)? else {
                break;
            };
            if sample.sync && (chosen.is_none() || by_then(&sample)) {
                chosen = Some((before, sample));
            }
            if sample.sync && !by_then(&sample) {
                break;
            }
        }
        let (walk, sample) =
            chosen.ok_or_else(|| bad("its picture has no sample a decoder can begin at"))?;
        walks[leader] = walk;
        sample
    };
    let begins = shown_at(&tracks[leader], &begin);
    let begins_at_ms = millis(begins, tracks[leader].timescale);
    // The other tracks from their sample shown when the picture begins; when it begins after the time, from the
    // time.
    let late = begins_at_ms > at_ms;
    let from = if late {
        i128::from(at_ms) * i128::from(tracks[leader].timescale) / 1000
    } else {
        i128::from(begins)
    };
    // Where each text track's first sample is written, in its timescale: the slice's beginning.
    let mut text_from: Vec<Option<i64>> = alloc::vec![None; tracks.len()];
    for (at, track) in tracks.iter().enumerate() {
        if at == leader {
            continue;
        }
        let target = from * i128::from(track.timescale) / i128::from(tracks[leader].timescale);
        let mut walk = Walk::default();
        let mut chosen = (walk.clone(), None);
        loop {
            let before = walk.clone();
            let Some(sample) = walk.next(track, &moov_bytes, length)? else {
                break;
            };
            let shown = shown_at(track, &sample);
            if chosen.1.is_some() && i128::from(shown) > target {
                break;
            }
            chosen = (before, Some(shown));
        }
        let text = TEXT.contains(&&track.handler);
        if text {
            text_from[at] = Some(i64::try_from(target.max(0)).unwrap_or(i64::MAX));
        }
        walks[at] = chosen.0;
    }
    prologue.extend(movie_box(&moov_bytes, &mvhd.whole, &tracks));
    let mut fragments = Fragments {
        file,
        length,
        moov: moov_bytes,
        next: alloc::vec![None; tracks.len()],
        last: alloc::vec![None; tracks.len()],
        tracks,
        walks,
        out: Cursor::new(prologue),
        sequence: 0,
        until_ms: 0,
        last_ms,
    };
    // One entry a track, in the tracks' order.
    for (at, text_begins) in text_from.into_iter().enumerate() {
        fragments.next[at] =
            fragments.walks[at].next(&fragments.tracks[at], &fragments.moov, length)?;
        if let Some(begins) = text_begins {
            fragments.begin_text(at, begins)?;
        }
    }
    fragments.until_ms = fragments.earliest_ms().unwrap_or(0);
    Ok((
        begins_at_ms,
        super::Body::Fragments(alloc::boxed::Box::new(fragments)),
    ))
}

fn boxed(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(body.len() + 8);
    bytes.extend_from_slice(&((body.len() + 8) as u32).to_be_bytes());
    bytes.extend_from_slice(kind);
    bytes.extend_from_slice(body);
    bytes
}

/// A full box: version and flags, then `body`.
fn full(kind: &[u8; 4], version: u8, flags: u32, body: &[u8]) -> Vec<u8> {
    let mut all = Vec::with_capacity(body.len() + 4);
    all.push(version);
    all.extend_from_slice(&flags.to_be_bytes()[1..]);
    all.extend_from_slice(body);
    boxed(kind, &all)
}

/// The `moov` of the fragmented stream: each track as it is with tables of nothing, and `mvex`.
fn movie_box(moov: &[u8], mvhd: &Range<usize>, tracks: &[Track]) -> Vec<u8> {
    let mut body = moov[mvhd.clone()].to_vec();
    let mut extends = Vec::new();
    for track in tracks {
        let mut stbl = moov[track.stsd.clone()].to_vec();
        stbl.extend(full(b"stts", 0, 0, &0u32.to_be_bytes()));
        stbl.extend(full(b"stsc", 0, 0, &0u32.to_be_bytes()));
        stbl.extend(full(b"stsz", 0, 0, &[0u8; 8]));
        stbl.extend(full(b"stco", 0, 0, &0u32.to_be_bytes()));
        let mut minf = Vec::new();
        for info in &track.media_info {
            minf.extend_from_slice(&moov[info.clone()]);
        }
        minf.extend(boxed(b"stbl", &stbl));
        let mut mdia = moov[track.mdhd.clone()].to_vec();
        mdia.extend_from_slice(&moov[track.hdlr.clone()]);
        mdia.extend(boxed(b"minf", &minf));
        let mut trak = moov[track.tkhd.clone()].to_vec();
        trak.extend(boxed(b"mdia", &mdia));
        body.extend(boxed(b"trak", &trak));
        let mut trex = Vec::new();
        trex.extend_from_slice(&track.id.to_be_bytes());
        trex.extend_from_slice(&1u32.to_be_bytes());
        trex.extend_from_slice(&[0u8; 12]);
        extends.extend(full(b"trex", 0, 0, &trex));
    }
    body.extend(boxed(b"mvex", &extends));
    boxed(b"moov", &body)
}

impl<R: Read + Seek> Fragments<R> {
    /// Begins text track `at` at `begins`, a time in its timescale: a sample that ended by then is passed over, and
    /// one that began before is written then, lasting what is left of it.
    fn begin_text(&mut self, at: usize, begins: i64) -> Result<(), SliceError> {
        let track = &self.tracks[at];
        while let Some(mut sample) = self.next[at] {
            let shown = shown_at(track, &sample);
            let ends = shown.saturating_add(i64::from(sample.duration));
            if ends <= begins && sample.duration > 0 {
                self.next[at] = self.walks[at].next(track, &self.moov, self.length)?;
                continue;
            }
            if shown < begins {
                // Written at `begins`: its decoding time there, shown when decoded, for the rest of its time.
                let delay = i64::try_from(track.delay).unwrap_or(i64::MAX);
                let own = begins.saturating_sub(delay).saturating_add(track.shift);
                sample.dts = u64::try_from(own).unwrap_or(0);
                sample.shown = 0;
                sample.duration = u32::try_from(ends.saturating_sub(begins)).unwrap_or(0);
                self.next[at] = Some(sample);
            }
            break;
        }
        Ok(())
    }

    /// The earliest written time of a sample not yet written, in milliseconds.
    fn earliest_ms(&self) -> Option<u64> {
        self.tracks
            .iter()
            .zip(self.next.iter().zip(&self.last))
            .filter_map(|(track, (next, last))| {
                let sample = written(track, next.as_ref()?, *last);
                Some(millis(
                    i64::try_from(sample.dts).unwrap_or(i64::MAX),
                    track.timescale,
                ))
            })
            .min()
    }

    /// Makes the next fragment into `out`; false when every sample was written.
    fn fragment(&mut self) -> Result<bool, SliceError> {
        let Some(earliest) = self.earliest_ms() else {
            return Ok(false);
        };
        if self.sequence > 0 && self.last_ms.is_some_and(|last| earliest > last) {
            return Ok(false);
        }
        // Fragments end every two seconds of the tracks' time; a stretch with nothing in it is passed over at
        // once, however far the next sample is. A fragment cut short by its bytes is followed by the rest of its
        // stretch.
        if earliest >= self.until_ms {
            let stretches = (earliest - self.until_ms) / FRAGMENT_MS + 1;
            self.until_ms = self
                .until_ms
                .saturating_add(stretches.saturating_mul(FRAGMENT_MS));
        }
        let mut runs: Vec<(usize, Vec<Sample>)> = Vec::new();
        let mut bytes = 0u64;
        let mut count = 0u32;
        'tracks: for at in 0..self.tracks.len() {
            let mut run = Vec::new();
            while let Some(sample) = self.next[at] {
                let track = &self.tracks[at];
                let sample = written(track, &sample, self.last[at]);
                let time = millis(
                    i64::try_from(sample.dts).unwrap_or(i64::MAX),
                    track.timescale,
                );
                let same = run
                    .first()
                    .is_none_or(|first: &Sample| first.description == sample.description);
                if time >= self.until_ms || !same {
                    break;
                }
                let full =
                    bytes + u64::from(sample.size) > FRAGMENT_BYTES || count >= FRAGMENT_SAMPLES;
                if full && !(runs.is_empty() && run.is_empty()) {
                    if !run.is_empty() {
                        runs.push((at, run));
                    }
                    break 'tracks;
                }
                bytes += u64::from(sample.size);
                count += 1;
                run.push(sample);
                self.last[at] = Some(sample.dts);
                self.next[at] = self.walks[at].next(track, &self.moov, self.length)?;
            }
            if !run.is_empty() {
                runs.push((at, run));
            }
        }
        if runs.is_empty() {
            return Ok(self.earliest_ms().is_some());
        }
        self.sequence += 1;
        let made = self.moof(&runs, bytes)?;
        self.out = Cursor::new(made);
        Ok(true)
    }

    /// The `moof` of `runs`, their samples as they are written, then their `mdat`, read from the file.
    fn moof(&mut self, runs: &[(usize, Vec<Sample>)], bytes: u64) -> Result<Vec<u8>, SliceError> {
        let trafs = |offsets: &[u32]| {
            let mut all = Vec::new();
            for ((at, run), offset) in runs.iter().zip(offsets) {
                let track = &self.tracks[*at];
                let first = run[0];
                let mut tfhd = track.id.to_be_bytes().to_vec();
                tfhd.extend_from_slice(&first.description.to_be_bytes());
                let mut traf = full(b"tfhd", 0, 0x02_0002, &tfhd);
                traf.extend(full(b"tfdt", 1, 0, &first.dts.to_be_bytes()));
                let mut trun = (run.len() as u32).to_be_bytes().to_vec();
                trun.extend_from_slice(&offset.to_be_bytes());
                for sample in run {
                    trun.extend_from_slice(&sample.duration.to_be_bytes());
                    trun.extend_from_slice(&sample.size.to_be_bytes());
                    let flags: u32 = if sample.sync {
                        0x0200_0000
                    } else {
                        0x0101_0000
                    };
                    trun.extend_from_slice(&flags.to_be_bytes());
                    let shown = i32::try_from(sample.shown).unwrap_or(i32::MAX);
                    trun.extend_from_slice(&shown.to_be_bytes());
                }
                traf.extend(full(b"trun", 1, 0x00_0F01, &trun));
                all.extend(boxed(b"traf", &traf));
            }
            all
        };
        let header = |trafs: Vec<u8>, sequence: u32| {
            let mut body = full(b"mfhd", 0, 0, &sequence.to_be_bytes());
            body.extend(trafs);
            boxed(b"moof", &body)
        };
        // The offsets depend on the size of the `moof`, which does not depend on them.
        let size = header(trafs(&alloc::vec![0; runs.len()]), self.sequence).len() as u32;
        let mut offsets = Vec::with_capacity(runs.len());
        let mut offset = size + 8;
        for (_, run) in runs {
            offsets.push(offset);
            let sizes = run
                .iter()
                .try_fold(0u32, |sum, sample| sum.checked_add(sample.size));
            offset = sizes
                .and_then(|sizes| offset.checked_add(sizes))
                .ok_or_else(|| bad("a fragment of more bytes than it may hold"))?;
        }
        let mut made = header(trafs(&offsets), self.sequence);
        made.extend_from_slice(&((bytes + 8) as u32).to_be_bytes());
        made.extend_from_slice(b"mdat");
        // Samples that lie side by side in the file are read together: a file may be far away.
        let mut beside: Option<Range<u64>> = None;
        for sample in runs.iter().flat_map(|(_, run)| run) {
            let end = sample.offset + u64::from(sample.size);
            match &mut beside {
                Some(range) if range.end == sample.offset => range.end = end,
                _ => {
                    let read = beside.replace(sample.offset..end);
                    read_onto(&mut self.file, read, &mut made)?;
                }
            }
        }
        read_onto(&mut self.file, beside, &mut made)?;
        Ok(made)
    }
}

impl<R: Read + Seek> Read for Fragments<R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        loop {
            let read = self.out.read(buffer)?;
            if read > 0 || buffer.is_empty() {
                return Ok(read);
            }
            let more = self.fragment().map_err(|why| match why {
                SliceError::Io(why) => why,
                other => io::Error::new(io::ErrorKind::InvalidData, other.to_string()),
            })?;
            if !more {
                return Ok(0);
            }
        }
    }
}

/// The track a file in fragments is begun by: its picture, else its first.
#[derive(Debug, Clone, Copy)]
struct Leader {
    id: u32,
    scale: u32,
    picture: bool,
    /// What its edit list moves it by: later by `delay`, earlier by `shift`.
    delay: u64,
    shift: i64,
}

impl Leader {
    fn of(movie: &Movie) -> Result<Leader, SliceError> {
        let moov = movie.moov.as_slice();
        let mut tracks: Vec<Leader> = Vec::new();
        for trak in &movie.traks {
            let Some(tkhd) = child(moov, trak.body.clone(), b"tkhd") else {
                continue;
            };
            let Some(id) = be32(
                moov,
                tkhd.body.start
                    + if version(moov, &tkhd.body) == 1 {
                        20
                    } else {
                        12
                    },
            ) else {
                continue;
            };
            let Some(mdia) = child(moov, trak.body.clone(), b"mdia") else {
                continue;
            };
            let (Some(mdhd), Some(hdlr)) = (
                child(moov, mdia.body.clone(), b"mdhd"),
                child(moov, mdia.body.clone(), b"hdlr"),
            ) else {
                continue;
            };
            let Some(scale) = be32(
                moov,
                mdhd.body.start
                    + if version(moov, &mdhd.body) == 1 {
                        20
                    } else {
                        12
                    },
            )
            .filter(|scale| *scale > 0) else {
                continue;
            };
            let picture = moov.get(hdlr.body.start + 8..hdlr.body.start + 12) == Some(b"vide");
            let (delay, shift) = match child(moov, trak.body.clone(), b"edts")
                .and_then(|edts| child(moov, edts.body.clone(), b"elst"))
            {
                Some(elst) => edits(moov, &elst.body, movie.scale, scale)?,
                None => (0, 0),
            };
            tracks.push(Leader {
                id,
                scale,
                picture,
                delay,
                shift,
            });
        }
        tracks
            .iter()
            .find(|track| track.picture)
            .or(tracks.first())
            .copied()
            .ok_or_else(|| bad("it has no track"))
    }

    /// When the track's first sample in `moof` is shown, in its timescale, its edits honoured, and whether a decoder
    /// can begin at it. `None` when the fragment has none of it.
    fn begins(&self, moof: &[u8]) -> Option<(i64, bool)> {
        let (decoded, after, sync) = leading(moof, self.id)?;
        let shown = i64::try_from(decoded)
            .unwrap_or(i64::MAX)
            .saturating_add(after)
            .saturating_sub(self.shift)
            .saturating_add(i64::try_from(self.delay).unwrap_or(0));
        Some((shown, sync))
    }
}

/// An MP4 already in fragments: its `ftyp` and `moov`, then everything from the `moof` at or before `at_ms` whose
/// picture a decoder can begin at.
fn fragmented<R: Read + Seek>(
    mut file: R,
    movie: &Movie,
    mut prologue: Vec<u8>,
    at_ms: u64,
    last_ms: Option<u64>,
) -> Result<(u64, super::Body<R>), SliceError> {
    let leader = Leader::of(movie)?;
    let mut chosen: Option<(u64, u64)> = None;
    for top in movie.tops.iter().filter(|top| &top.kind == b"moof") {
        let Some((shown, sync)) = leader.begins(&read_box(&mut file, top)?) else {
            continue;
        };
        let shown = millis(shown, leader.scale);
        if sync && (chosen.is_none() || shown <= at_ms) {
            chosen = Some((top.start, shown));
        }
        if shown > at_ms && chosen.is_some() {
            break;
        }
    }
    let (start, begins_at_ms) =
        chosen.ok_or_else(|| bad("no fragment begins with a picture a decoder can begin at"))?;
    prologue.extend_from_slice(&movie.moov);
    let mut end = movie.tops.last().map_or(start, |top| top.end);
    if let Some(last_ms) = last_ms {
        let after = |top: &&Top| &top.kind == b"moof" && top.start > start;
        for top in movie.tops.iter().filter(after) {
            if let Some((shown, _)) = leader.begins(&read_box(&mut file, top)?)
                && millis(shown, leader.scale) > last_ms
            {
                end = top.start;
                break;
            }
        }
    }
    file.seek(SeekFrom::Start(start))?;
    Ok((
        begins_at_ms,
        super::Body::Copy {
            prologue: Cursor::new(prologue),
            rest: file.take(end - start),
        },
    ))
}

/// The decoding time a `moof` gives track `id`, how long after it its first sample is shown, and whether that is one a
/// decoder can begin at.
fn leading(moof: &[u8], id: u32) -> Option<(u64, i64, bool)> {
    let whole = children(moof, 0..moof.len()).into_iter().next()?;
    for traf in children(moof, whole.body.clone())
        .into_iter()
        .filter(|inner| &inner.kind == b"traf")
    {
        let tfhd = child(moof, traf.body.clone(), b"tfhd")?;
        if be32(moof, tfhd.body.start + 4)? != id {
            continue;
        }
        let tfdt = child(moof, traf.body.clone(), b"tfdt")?;
        let time = if version(moof, &tfdt.body) == 1 {
            be64(moof, tfdt.body.start + 4)?
        } else {
            u64::from(be32(moof, tfdt.body.start + 4)?)
        };
        // The first sample's flags: the run's own first, else the fragment's default, else taken as one.
        let tfhd_flags = be32(moof, tfhd.body.start)? & 0x00FF_FFFF;
        let mut field = tfhd.body.start + 8;
        let mut default = None;
        for (flag, size) in [(0x1, 8), (0x2, 4), (0x8, 4), (0x10, 4), (0x20, 4)] {
            if tfhd_flags & flag != 0 {
                if flag == 0x20 {
                    default = be32(moof, field);
                }
                field += size;
            }
        }
        let trun = child(moof, traf.body.clone(), b"trun")?;
        let trun_flags = be32(moof, trun.body.start)? & 0x00FF_FFFF;
        let field_of = |flag: u32| {
            // The run's own fields come before its first sample's, each there or not.
            let before = [(0x1, 4), (0x4, 4), (0x100, 4), (0x200, 4), (0x400, 4)];
            let skipped: usize = before
                .iter()
                .filter(|(named, _)| *named < flag && trun_flags & named != 0)
                .map(|(_, size)| size)
                .sum();
            (trun_flags & flag != 0)
                .then(|| be32(moof, trun.body.start + 8 + skipped))
                .flatten()
        };
        let first = field_of(0x4).or(field_of(0x400)).or(default);
        // Offsets before the decoding time are written in either version of the box.
        let after = field_of(0x800).map_or(0, |after| i64::from(after as i32));
        let sync = first.is_none_or(|flags| flags & 0x0001_0000 == 0);
        return Some((time, after, sync));
    }
    None
}

#[cfg(test)]
mod tests;
