//! AVI, OpenDML's files of several `RIFF` parts among them: what the header list says of its tracks, and a reading that
//! begins at a time, made from the index.
//!
//! An AVI keeps no times: a track's time is how many of its chunks, or bytes, came before. So a reading begun in the
//! middle begins its picture at a key frame the index names, and its sound at the chunks of the same moment.

use alloc::collections::VecDeque;
use std::io::{self, Cursor, Read, Seek, SeekFrom};

use areyto_api::error;
use areyto_api::guatiao::library::ProviderError;

extern crate alloc;

/// The most of a header list read, in bytes. Real ones hold a few thousand, and an OpenDML index of indexes.
pub const MAX_HEADER: u64 = 4 * 1024 * 1024;
/// The most chunks walked in the header, or looking for the index.
pub const MAX_CHUNKS: usize = 4096;
/// The most tracks a file may say.
pub const MAX_STREAMS: usize = 64;
/// The most of an index read, in bytes: the old one, or one track's parts together. Some four million chunks.
pub const MAX_INDEX: u64 = 64 * 1024 * 1024;
/// The most parts an index of indexes may name.
pub const MAX_PARTS: usize = 4096;
/// The most read of a list of information, in bytes.
const MAX_INFO: u64 = 64 * 1024;
/// How long before the time asked for a reading begins, so that a decoder has its pictures, in milliseconds.
const LEAD_MS: u64 = 1_000;
/// The most sound chunks of a track taken from before the picture a reading begins at.
const MAX_AHEAD: usize = 512;

/// One track, as its header list says it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Stream {
    /// `vids`, `auds` or `txts`.
    pub kind: [u8; 4],
    /// The codec its header names, for a picture.
    pub handler: [u8; 4],
    /// Its format: a `BITMAPINFOHEADER` for a picture, a `WAVEFORMATEX` for sound.
    pub format: Vec<u8>,
    /// With `rate`, how long one unit lasts: `scale / rate` seconds.
    pub scale: u32,
    /// See `scale`.
    pub rate: u32,
    /// The unit it begins at.
    pub start: u32,
    /// How many units it has, in this file's first part alone for some writers.
    pub length: u32,
    /// The bytes of a unit; 0 when a chunk is one.
    pub sample_size: u32,
    /// Its name.
    pub name: Option<String>,
    /// Where its indexes are, for an OpenDML file.
    parts: Vec<u64>,
}

impl Stream {
    /// `units` of this track in milliseconds; 0 for a track that says no rate.
    pub fn millis(&self, units: u64) -> u64 {
        (u128::from(units) * u128::from(self.scale) * 1000)
            .checked_div(u128::from(self.rate))
            .and_then(|ms| u64::try_from(ms).ok())
            .unwrap_or(0)
    }

    /// The units a chunk of `size` bytes is, as a demuxer counts them.
    fn units(&self, size: u32) -> u64 {
        if self.sample_size > 0 {
            return u64::from(size);
        }
        // A sound whose chunks hold several blocks of its format counts each.
        let block = (self.kind == *b"auds")
            .then(|| self.format.get(12..14))
            .flatten()
            .map_or(0, |b| u32::from(u16::from_le_bytes([b[0], b[1]])));
        match block {
            0 => 1,
            block => u64::from(size.div_ceil(block)),
        }
    }

    /// The time of the middle of the `size` units that follow `units`, in milliseconds.
    fn middle(&self, units: u64, size: u64) -> u64 {
        (self.at(units).saturating_add(self.at(units + size))) / 2
    }

    /// The time `units` into the track, in milliseconds on the file's clock.
    fn at(&self, units: u64) -> u64 {
        let start = u64::from(self.start);
        match self.sample_size {
            0 => self.millis(start + units),
            size => self.millis(start + units / u64::from(size)),
        }
    }
}

/// What an AVI's header says.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Avi {
    /// Its tracks, in order.
    pub streams: Vec<Stream>,
    /// Microseconds a frame, by the main header.
    pub frame_us: u32,
    /// Frames of the first part, by the main header.
    pub frames: u32,
    /// The picture's width and height, by the main header.
    pub size: (u32, u32),
    /// Frames of every part, where OpenDML's header says.
    pub all_frames: Option<u32>,
    /// The `INFO` list's name.
    pub title: Option<String>,
    /// The header list's chunks, as they are.
    header: Vec<u8>,
    /// Where the media's list type (`movi`) lies, and where its chunks end.
    media: u64,
    media_end: u64,
}

impl Avi {
    /// How long it plays, in milliseconds: its first picture track's frames at its rate, OpenDML's count of all parts
    /// where the header gives one; the main header's frames without a picture track that says; else its longest sound.
    pub fn duration_ms(&self) -> Option<u64> {
        let picture = self.streams.iter().find(|s| s.kind == *b"vids");
        let by_picture = picture.map(|s| {
            let frames = self.all_frames.filter(|n| *n > 0).unwrap_or(s.length);
            s.millis(u64::from(frames))
        });
        let by_header = picture.is_some().then(|| {
            let frames = self.all_frames.filter(|n| *n > 0).unwrap_or(self.frames);
            u64::from(frames) * u64::from(self.frame_us) / 1000
        });
        let by_sound = self
            .streams
            .iter()
            .filter(|s| s.kind == *b"auds")
            .map(|s| s.millis(u64::from(s.length)))
            .max();
        [by_picture, by_header, by_sound]
            .into_iter()
            .flatten()
            .find(|ms| *ms > 0)
    }
}

fn bad(why: &str) -> ProviderError {
    error::bad_value(&format!("not an AVI file this can read: {why}"))
}

fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

fn u16_at(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(at..at + 2)?.try_into().ok()?))
}

fn u64_at(b: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_le_bytes(b.get(at..at + 8)?.try_into().ok()?))
}

/// The chunks of a list's body: each id, body and where its header begins. A chunk that says more than is left has
/// what is left.
fn chunks(list: &[u8]) -> impl Iterator<Item = ([u8; 4], &[u8], usize)> {
    let mut at = 0;
    core::iter::from_fn(move || {
        let id: [u8; 4] = list.get(at..at + 4)?.try_into().ok()?;
        let size = usize::try_from(u32_at(list, at + 4)?).ok()?;
        let begins = at;
        let body = at + 8;
        let body = &list[body..body.saturating_add(size).min(list.len())];
        at = (at + 8).saturating_add(size.saturating_add(size & 1));
        Some((id, body, begins))
    })
}

fn text(bytes: &[u8]) -> Option<String> {
    let bytes = bytes.split(|&b| b == 0).next().unwrap_or_default();
    let said = String::from_utf8_lossy(&bytes[..bytes.len().min(1024)])
        .trim()
        .to_string();
    (!said.is_empty()).then_some(said)
}

fn stream_list(list: &[u8]) -> Result<Stream, ProviderError> {
    let mut stream = Stream::default();
    for (id, body, _) in chunks(list).take(MAX_CHUNKS) {
        match &id {
            b"strh" => {
                let field =
                    |at| u32_at(body, at).ok_or_else(|| bad("a stream header is cut short"));
                stream.kind = field(0)?.to_le_bytes();
                stream.handler = field(4)?.to_le_bytes();
                stream.scale = field(20)?;
                stream.rate = field(24)?;
                stream.start = field(28)?;
                stream.length = field(32)?;
                stream.sample_size = field(44)?;
            }
            b"strf" => stream.format = body.to_vec(),
            b"strn" => stream.name = text(body),
            // An index of indexes: four words an entry, of type 0.
            b"indx" if u16_at(body, 0) == Some(4) && body.get(3) == Some(&0) => {
                let count = u32_at(body, 4).unwrap_or(0);
                stream.parts = (0..usize::try_from(count).unwrap_or(0).min(MAX_PARTS))
                    .map_while(|n| u64_at(body, 24 + 16 * n))
                    .filter(|offset| *offset > 0)
                    .collect();
            }
            _ => {}
        }
    }
    // As a demuxer reads them: a picture's chunk is one unit, and sound's units are its format's blocks.
    let block = stream
        .format
        .get(12..14)
        .map_or(0, |b| u32::from(u16::from_le_bytes([b[0], b[1]])));
    match &stream.kind {
        b"vids" => stream.sample_size = 0,
        b"auds" if stream.sample_size > 0 && block > 0 => stream.sample_size = block,
        _ => {}
    }
    Ok(stream)
}

fn header_list(avi: &mut Avi, list: &[u8]) -> Result<(), ProviderError> {
    for (id, body, _) in chunks(list).take(MAX_CHUNKS) {
        match (&id, body.get(..4)) {
            (b"avih", _) => {
                avi.frame_us = u32_at(body, 0).unwrap_or(0);
                avi.frames = u32_at(body, 16).unwrap_or(0);
                avi.size = (u32_at(body, 32).unwrap_or(0), u32_at(body, 36).unwrap_or(0));
            }
            (b"LIST", Some(b"strl")) => {
                if avi.streams.len() == MAX_STREAMS {
                    return Err(bad(&format!("it says more than {MAX_STREAMS} streams")));
                }
                avi.streams.push(stream_list(&body[4..])?);
            }
            (b"LIST", Some(b"odml")) => {
                for (id, body, _) in chunks(&body[4..]).take(MAX_CHUNKS) {
                    if id == *b"dmlh" {
                        avi.all_frames = u32_at(body, 0);
                    }
                }
            }
            (b"LIST", Some(b"INFO")) => info_list(avi, &body[4..]),
            _ => {}
        }
    }
    Ok(())
}

fn info_list(avi: &mut Avi, list: &[u8]) {
    for (id, body, _) in chunks(list).take(MAX_CHUNKS) {
        if id == *b"INAM" {
            avi.title = text(body);
        }
    }
}

/// Reads the next `N` bytes, or `None` at the file's end.
fn take<const N: usize>(file: &mut impl Read) -> io::Result<Option<[u8; N]>> {
    let mut bytes = [0; N];
    let mut got = 0;
    while got < N {
        match file.read(&mut bytes[got..])? {
            0 => return Ok(None),
            read => got += read,
        }
    }
    Ok(Some(bytes))
}

/// Up to `length` bytes from `at`.
fn read_at<R: Read + Seek>(file: &mut R, at: u64, length: u64) -> io::Result<Vec<u8>> {
    file.seek(SeekFrom::Start(at))?;
    let mut bytes = Vec::new();
    file.by_ref().take(length).read_to_end(&mut bytes)?;
    Ok(bytes)
}

/// Reads the header of an AVI, up to where its media begin: nothing of the media or the index.
///
/// # Errors
///
/// `bad_value` for a file that is no AVI this reads, naming why, and the file's own errors.
pub fn header<R: Read + Seek>(file: &mut R) -> Result<Avi, ProviderError> {
    let io = |why: io::Error| areyto_kit::from_io(&why);
    let size = file.seek(SeekFrom::End(0)).map_err(io)?;
    file.seek(SeekFrom::Start(0)).map_err(io)?;
    let head = take::<12>(file).map_err(io)?;
    if !head.is_some_and(|h| h.starts_with(b"RIFF") && h[8..] == *b"AVI ") {
        return Err(bad("it does not begin as one"));
    }
    let mut avi = Avi::default();
    let mut at = 12;
    for _ in 0..MAX_CHUNKS {
        file.seek(SeekFrom::Start(at)).map_err(io)?;
        let Some(chunk) = take::<8>(file).map_err(io)? else {
            break;
        };
        let id: [u8; 4] = [chunk[0], chunk[1], chunk[2], chunk[3]];
        let length = u64::from(u32_at(&chunk, 4).unwrap_or(0));
        if id == *b"LIST" {
            let Some(form) = take::<4>(file).map_err(io)? else {
                break;
            };
            let body = length.saturating_sub(4);
            match &form {
                b"movi" => {
                    avi.media = at + 8;
                    // A writer cut off before it was done says 0.
                    avi.media_end = match body {
                        0 => size,
                        _ => (at + 8).saturating_add(length).min(size),
                    };
                    break;
                }
                b"hdrl" => {
                    if body > MAX_HEADER {
                        return Err(bad(&format!("a header of more than {MAX_HEADER} bytes")));
                    }
                    let list = read_at(file, at + 12, body).map_err(io)?;
                    header_list(&mut avi, &list)?;
                    avi.header = list;
                }
                b"INFO" => {
                    let list = read_at(file, at + 12, body.min(MAX_INFO)).map_err(io)?;
                    info_list(&mut avi, &list);
                }
                _ => {}
            }
        }
        at = at.saturating_add(8 + length + (length & 1));
    }
    if avi.streams.is_empty() {
        return Err(bad("its header names no stream"));
    }
    if avi.media == 0 {
        return Err(bad("it has no media list"));
    }
    Ok(avi)
}

/// Where the old index lies and how long it is: the chunk `idx1` after the media.
fn old_index<R: Read + Seek>(file: &mut R, avi: &Avi) -> io::Result<Option<(u64, u64)>> {
    let mut at = avi.media_end.saturating_add(avi.media_end & 1);
    for _ in 0..MAX_CHUNKS {
        file.seek(SeekFrom::Start(at))?;
        let Some(chunk) = take::<8>(file)? else {
            break;
        };
        let length = u64::from(u32_at(&chunk, 4).unwrap_or(0));
        if chunk.starts_with(b"idx1") {
            return Ok((length >= 16).then_some((at + 8, length.min(MAX_INDEX))));
        }
        at = at.saturating_add(8 + length + (length & 1));
    }
    Ok(None)
}

/// Whether the file says where its chunks are, which a reading begun in the middle needs.
///
/// # Errors
///
/// The file cannot be read.
pub fn indexed<R: Read + Seek>(file: &mut R, avi: &Avi) -> io::Result<bool> {
    Ok(avi.streams.iter().any(|s| !s.parts.is_empty()) || old_index(file, avi)?.is_some())
}

/// A chunk of a track, as the index names it.
#[derive(Debug, Clone, Copy)]
struct Entry {
    /// Where its header lies.
    at: u64,
    size: u32,
    key: bool,
}

/// The two digits a chunk of the media begins with, and whether the rest is a track's (`dc`, `db`, `wb`, `tx`).
fn track_of(id: [u8; 4]) -> Option<usize> {
    let digit = |b: u8| b.is_ascii_digit().then(|| usize::from(b - b'0'));
    let number = digit(id[0])? * 10 + digit(id[1])?;
    matches!(&id[2..], b"dc" | b"db" | b"wb" | b"tx").then_some(number)
}

/// The index of a file: the old one, or each track's parts.
enum Index {
    Old {
        entries: Vec<u8>,
        /// What an entry's offset is counted from.
        base: u64,
    },
    Parts,
}

impl Index {
    fn of<R: Read + Seek>(file: &mut R, avi: &Avi) -> io::Result<Option<Index>> {
        if avi.streams.iter().any(|s| !s.parts.is_empty()) {
            return Ok(Some(Index::Parts));
        }
        let Some((at, length)) = old_index(file, avi)? else {
            return Ok(None);
        };
        let entries = read_at(file, at, length)?;
        // An offset counts from the media's list type; some writers count from the file's beginning.
        let first = (entries.get(..4), u32_at(&entries, 8).map(u64::from));
        let mut base = avi.media;
        if let (Some(id), Some(offset)) = first {
            let named = read_at(file, avi.media.saturating_add(offset), 4)?;
            if named != id && read_at(file, offset, 4)? == id {
                base = 0;
            }
        }
        Ok(Some(Index::Old { entries, base }))
    }

    /// Calls `each` with every chunk of track `number`, in order, until it answers `false`.
    fn each<R: Read + Seek>(
        &self,
        file: &mut R,
        avi: &Avi,
        number: usize,
        each: &mut dyn FnMut(Entry) -> bool,
    ) -> io::Result<()> {
        match self {
            Index::Old { entries, base } => {
                for entry in entries.as_chunks::<16>().0 {
                    if track_of([entry[0], entry[1], entry[2], entry[3]]) != Some(number) {
                        continue;
                    }
                    let found = Entry {
                        at: base.saturating_add(u64::from(u32_at(entry, 8).unwrap_or(0))),
                        size: u32_at(entry, 12).unwrap_or(0),
                        key: u32_at(entry, 4).unwrap_or(0) & 0x10 != 0,
                    };
                    if !each(found) {
                        break;
                    }
                }
            }
            Index::Parts => {
                // Parts lie one after another: one that begins before the end of the last one read is not read, so all
                // of them together are no more than the file.
                let mut end = 0;
                let mut room = MAX_INDEX;
                let parts = avi.streams.get(number).map_or(&[][..], |s| &s.parts);
                for &part in parts {
                    if part < end {
                        continue;
                    }
                    let head = read_at(file, part, 32)?;
                    // Two words an entry, of type 1: a list of chunks.
                    if u16_at(&head, 8) != Some(2) || head.get(11) != Some(&1) {
                        break;
                    }
                    let (Some(count), Some(base)) = (u32_at(&head, 12), u64_at(&head, 20)) else {
                        break;
                    };
                    let length = u64::from(count).saturating_mul(8).min(room);
                    let entries = read_at(file, part.saturating_add(32), length)?;
                    room -= entries.len() as u64;
                    end = part.saturating_add(32 + entries.len() as u64);
                    for entry in entries.as_chunks::<8>().0 {
                        let data = base.saturating_add(u64::from(u32_at(entry, 0).unwrap_or(0)));
                        let size = u32_at(entry, 4).unwrap_or(0);
                        let found = Entry {
                            // The offset is of the chunk's body.
                            at: data.saturating_sub(8),
                            size: size & 0x7fff_ffff,
                            key: size & 0x8000_0000 == 0,
                        };
                        if !each(found) {
                            return Ok(());
                        }
                    }
                }
            }
        }
        Ok(())
    }
}

/// Where a reading begins.
struct Start {
    /// The key frame's chunk.
    at: u64,
    time_ms: u64,
    /// The units of each track that come before `at`.
    before: Vec<u64>,
    /// Sound chunks of that moment that lie before `at`, each its place and track.
    ahead: Vec<(u64, usize)>,
}

fn start<R: Read + Seek>(file: &mut R, avi: &Avi, at_ms: u64) -> io::Result<Option<Start>> {
    let target = at_ms.saturating_sub(LEAD_MS);
    let Some(index) = Index::of(file, avi)? else {
        return Ok(None);
    };
    let mut before = vec![0; avi.streams.len()];
    let picture = avi.streams.iter().position(|s| s.kind == *b"vids");
    // Sound alone begins at any chunk: its first track leads.
    let Some(lead) = picture.or_else(|| avi.streams.iter().position(|s| s.kind == *b"auds")) else {
        return Ok(None);
    };
    let stream = &avi.streams[lead];
    let mut units = 0;
    let mut found = None;
    index.each(file, avi, lead, &mut |entry| {
        let time = stream.at(units);
        if time > target {
            return false;
        }
        if entry.key || picture.is_none() {
            found = Some((entry.at, time, units));
        }
        units += stream.units(entry.size);
        true
    })?;
    let Some((at, time_ms, units)) = found.filter(|(_, _, units)| *units > 0) else {
        return Ok(None);
    };
    before[lead] = units;
    let mut ahead = Vec::new();
    for (number, stream) in avi.streams.iter().enumerate() {
        if number == lead {
            continue;
        }
        let mut units = 0;
        let mut near = VecDeque::new();
        index.each(file, avi, number, &mut |entry| {
            if entry.at >= at {
                return false;
            }
            let size = stream.units(entry.size);
            // A chunk belongs to the moment its middle is in.
            if stream.kind == *b"auds" && stream.middle(units, size) >= time_ms {
                near.push_back((entry.at, number));
                if near.len() > MAX_AHEAD {
                    near.pop_front();
                }
            }
            units += size;
            true
        })?;
        before[number] = units;
        ahead.extend(near);
    }
    ahead.sort_unstable();
    Ok(Some(Start {
        at,
        time_ms,
        before,
        ahead,
    }))
}

/// The bytes before the media of a reading: the file's header list, every track begun at 0 and no index named.
fn opening(avi: &Avi) -> Vec<u8> {
    let mut header = avi.header.clone();
    let mut patched = Vec::new();
    for (id, body, at) in chunks(&avi.header).take(MAX_CHUNKS) {
        if id != *b"LIST" || body.get(..4) != Some(b"strl") {
            continue;
        }
        for (id, _, inner) in chunks(&body[4..]).take(MAX_CHUNKS) {
            patched.push((id, at + 12 + inner));
        }
    }
    for (id, at) in patched {
        match &id {
            b"strh" => {
                if let Some(start) = header.get_mut(at + 8 + 28..at + 8 + 32) {
                    start.fill(0);
                }
            }
            b"indx" => header[at..at + 4].copy_from_slice(b"JUNK"),
            _ => {}
        }
    }
    let mut out = b"RIFF\0\0\0\0AVI LIST".to_vec();
    let length = u32::try_from(header.len() + 4).unwrap_or(u32::MAX);
    out.extend_from_slice(&length.to_le_bytes());
    out.extend_from_slice(b"hdrl");
    out.append(&mut header);
    if out.len() % 2 == 1 {
        out.push(0);
    }
    // Sizes of 0: the media run to the end of what is read, however long.
    out.extend_from_slice(b"LIST\0\0\0\0movi");
    out
}

/// A reading of an AVI, from its beginning or from a place in the middle.
#[derive(Debug)]
pub struct Begun<R> {
    file: R,
    /// Bytes made here, read first.
    made: Cursor<Vec<u8>>,
    /// What is left of the chunk being copied, and the pad byte after it.
    left: u64,
    middle: Option<Middle>,
}

#[derive(Debug)]
struct Middle {
    streams: Vec<Stream>,
    /// Sound chunks still to be taken from before the key frame.
    ahead: VecDeque<(u64, usize)>,
    /// Where the media are read on.
    next: u64,
    /// The units of each track before `next`.
    units: Vec<u64>,
    time_ms: u64,
}

impl<R: Read + Seek> Begun<R> {
    /// Makes ready the header of the next chunk to copy. `false` at the end.
    fn advance(&mut self) -> io::Result<bool> {
        let Some(middle) = &mut self.middle else {
            return Ok(false);
        };
        loop {
            let ahead = middle.ahead.pop_front();
            let at = ahead.map_or(middle.next, |(at, _)| at);
            self.file.seek(SeekFrom::Start(at))?;
            let Some(chunk) = take::<8>(&mut self.file)? else {
                return Ok(false);
            };
            let id = [chunk[0], chunk[1], chunk[2], chunk[3]];
            let size = u32_at(&chunk, 4).unwrap_or(0);
            let padded = u64::from(size) + u64::from(size & 1);
            if ahead.is_none() {
                // A list is walked into, a further part of the file too: only its header is passed over.
                if id == *b"LIST" || id == *b"RIFF" {
                    middle.next = at + 12;
                    continue;
                }
                middle.next = at + 8 + padded;
            }
            let Some((number, stream)) =
                track_of(id).and_then(|n| Some((n, middle.streams.get(n)?)))
            else {
                // Padding and indexes are left out; anything that is no chunk ends the media.
                match id.iter().all(|b| b.is_ascii_graphic() || *b == b' ') {
                    true => continue,
                    false => return Ok(false),
                }
            };
            if ahead.is_none() {
                let units = stream.units(size);
                let before = middle.units[number];
                middle.units[number] += units;
                if stream.kind == *b"auds" && stream.middle(before, units) < middle.time_ms {
                    continue;
                }
            }
            self.made = Cursor::new(chunk.to_vec());
            self.left = padded;
            return Ok(true);
        }
    }
}

impl<R: Read + Seek> Read for Begun<R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if buffer.is_empty() {
            return Ok(0);
        }
        loop {
            let read = self.made.read(buffer)?;
            if read > 0 {
                return Ok(read);
            }
            if self.middle.is_none() {
                return self.file.read(buffer);
            }
            if self.left > 0 {
                let most = usize::try_from(self.left).map_or(buffer.len(), |l| l.min(buffer.len()));
                let read = self.file.read(&mut buffer[..most])?;
                self.left -= read as u64;
                if read > 0 {
                    return Ok(read);
                }
                // The file ends inside the chunk.
                return Ok(0);
            }
            if !self.advance()? {
                return Ok(0);
            }
        }
    }
}

/// The time of the first picture a decoder can begin at, by the index: not 0 where a capture dropped its first frames,
/// which are empty chunks that count all the same.
fn first_picture_ms<R: Read + Seek>(file: &mut R, avi: &Avi) -> io::Result<u64> {
    let picture = avi.streams.iter().position(|s| s.kind == *b"vids");
    let (Some(index), Some(number)) = (Index::of(file, avi)?, picture) else {
        return Ok(0);
    };
    let stream = &avi.streams[number];
    let (mut units, mut first) = (0, 0);
    index.each(file, avi, number, &mut |entry| {
        if entry.key && entry.size > 0 {
            first = stream.at(units);
            return false;
        }
        units += stream.units(entry.size);
        true
    })?;
    Ok(first)
}

/// Reads `file` from a key frame at or a little before `at_ms`, and says that frame's time. The whole file, saying its
/// first picture's time, when there is no such frame after the first.
///
/// # Errors
///
/// The file cannot be read.
pub fn begin<R: Read + Seek>(mut file: R, avi: &Avi, at_ms: u64) -> io::Result<(Begun<R>, u64)> {
    let found = match at_ms > LEAD_MS {
        true => start(&mut file, avi, at_ms)?,
        false => None,
    };
    let Some(found) = found else {
        let first = first_picture_ms(&mut file, avi)?;
        file.seek(SeekFrom::Start(0))?;
        let whole = Begun {
            file,
            made: Cursor::new(Vec::new()),
            left: 0,
            middle: None,
        };
        return Ok((whole, first));
    };
    let middle = Middle {
        streams: avi.streams.clone(),
        ahead: found.ahead.into(),
        next: found.at,
        units: found.before,
        time_ms: found.time_ms,
    };
    let begun = Begun {
        file,
        made: Cursor::new(opening(avi)),
        left: 0,
        middle: Some(middle),
    };
    Ok((begun, found.time_ms))
}
