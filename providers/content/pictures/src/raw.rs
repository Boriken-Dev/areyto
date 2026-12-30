//! Camera raws: which one a file is, and the finished JPEG its camera put inside.
//!
//! Most raws are TIFFs: directories of tags, some naming a JPEG by its place and length. A camera writes one or more,
//! from a thumbnail to the whole picture, and the largest is what the picture looks like. The sensor's own data is not
//! developed here.

use std::io::{self, Cursor, Read, Seek, SeekFrom};

use areyto_api::guatiao::library::ProviderError;
use areyto_kit::from_io;

use crate::format;

/// The most directories read of one file; a loop of them ends sooner, none being read twice.
const DIRECTORIES: usize = 32;
/// The most tags read of one directory.
const TAGS: u16 = 1024;
/// The most directories one tag may name.
const NAMED: u32 = 16;
/// The most segments passed over looking for a JPEG's size.
const SEGMENTS: usize = 256;
/// The most bytes of a JPEG taken out of a raw.
pub(crate) const MAX_JPEG: u64 = 64 * 1024 * 1024;

/// What a Fujifilm raw begins with, and where it says its JPEG is.
const RAF: &[u8] = b"FUJIFILMCCD-RAW ";
const RAF_JPEG: u64 = 84;

mod tag {
    pub const JPEG_FROM_RAW: u16 = 0x002e;
    pub const COMPRESSION: u16 = 0x0103;
    pub const PHOTOMETRIC: u16 = 0x0106;
    pub const MAKE: u16 = 0x010f;
    pub const STRIP_OFFSETS: u16 = 0x0111;
    pub const ORIENTATION: u16 = 0x0112;
    pub const STRIP_LENGTHS: u16 = 0x0117;
    pub const DIRECTORIES: u16 = 0x014a;
    pub const JPEG_OFFSET: u16 = 0x0201;
    pub const JPEG_LENGTH: u16 = 0x0202;
    pub const DNG_VERSION: u16 = 0xc612;
}

/// The ways a sensor's data is told in a TIFF: how its samples are to be read, and the makers' own compressions.
const SENSOR: [u32; 2] = [32803, 34892];
const MAKERS_OWN: [u32; 6] = [32767, 32769, 32770, 34316, 34713, 65535];

/// A finished JPEG inside a raw.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Inner {
    /// Where it begins in the file, and how long it is.
    pub offset: u64,
    pub length: u64,
    /// Its size as it is written, before it is turned.
    pub width: u32,
    pub height: u32,
    /// The EXIF orientation the raw says, where it says one.
    pub turn: Option<u8>,
}

/// What the directories of a TIFF say.
#[derive(Debug, Default)]
struct Directories {
    make: Option<String>,
    turn: Option<u8>,
    dng: bool,
    sensor: bool,
    jpegs: Vec<(u64, u64)>,
}

/// The order of a TIFF's bytes.
#[derive(Debug, Clone, Copy)]
enum Order {
    Little,
    Big,
}

impl Order {
    fn short(self, b: [u8; 2]) -> u16 {
        match self {
            Order::Little => u16::from_le_bytes(b),
            Order::Big => u16::from_be_bytes(b),
        }
    }

    fn long(self, b: [u8; 4]) -> u32 {
        match self {
            Order::Little => u32::from_le_bytes(b),
            Order::Big => u32::from_be_bytes(b),
        }
    }
}

/// One tag of a directory: its value, or where that lies when it is longer than four bytes.
#[derive(Clone, Copy)]
struct Entry {
    tag: u16,
    kind: u16,
    count: u32,
    value: [u8; 4],
}

impl Entry {
    /// The value of a tag that holds one number.
    fn number(&self, order: Order) -> Option<u32> {
        match (self.kind, self.count) {
            (3, 1) => Some(u32::from(order.short([self.value[0], self.value[1]]))),
            (4 | 13, 1) => Some(order.long(self.value)),
            _ => None,
        }
    }
}

/// Fills `buf` from `at`; false when the file ends before.
fn read_at(from: &mut (impl Read + Seek), at: u64, buf: &mut [u8]) -> io::Result<bool> {
    from.seek(SeekFrom::Start(at))?;
    match from.read_exact(buf) {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => Ok(false),
        Err(e) => Err(e),
    }
}

/// The TIFF directories of `from`, of the magic numbers a raw may have; `None` when it is no such file. A directory
/// the file ends before, or a value that makes no sense, is left out.
fn directories(from: &mut (impl Read + Seek)) -> io::Result<Option<Directories>> {
    let mut head = [0; 8];
    if !read_at(from, 0, &mut head)? {
        return Ok(None);
    }
    let order = match &head[..4] {
        b"II*\0" | b"IIU\0" | b"IIRO" | b"IIRS" => Order::Little,
        b"MM\0*" | b"MMOR" => Order::Big,
        _ => return Ok(None),
    };
    let panasonic = &head[..4] == b"IIU\0";
    let mut found = Directories::default();
    let mut next = vec![order.long([head[4], head[5], head[6], head[7]])];
    let mut seen: Vec<u32> = Vec::new();
    while let Some(at) = next.pop() {
        if at == 0 || seen.contains(&at) || seen.len() >= DIRECTORIES {
            continue;
        }
        let first = seen.is_empty();
        seen.push(at);
        let Some((entries, following)) = directory(from, u64::from(at), order)? else {
            continue;
        };
        next.push(following);
        let one = |tag: u16| {
            entries
                .iter()
                .find(|entry| entry.tag == tag)
                .and_then(|entry| entry.number(order))
        };
        if first {
            found.turn = one(tag::ORIENTATION)
                .and_then(|turn| u8::try_from(turn).ok())
                .filter(|turn| (1..=8).contains(turn));
            found.dng = entries.iter().any(|entry| entry.tag == tag::DNG_VERSION);
            if let Some(entry) = entries.iter().find(|entry| entry.tag == tag::MAKE) {
                found.make = text(from, entry, order)?;
            }
        }
        let compression = one(tag::COMPRESSION);
        let sensor = one(tag::PHOTOMETRIC).is_some_and(|how| SENSOR.contains(&how))
            || compression.is_some_and(|how| MAKERS_OWN.contains(&how));
        found.sensor |= sensor;
        if let Some(place) = one(tag::JPEG_OFFSET).zip(one(tag::JPEG_LENGTH)) {
            found.jpegs.push((place.0.into(), place.1.into()));
        }
        // A picture of one JPEG strip is a JPEG file; a sensor's is lossless and no picture yet.
        if matches!(compression, Some(6 | 7))
            && !sensor
            && let Some(place) = one(tag::STRIP_OFFSETS).zip(one(tag::STRIP_LENGTHS))
        {
            found.jpegs.push((place.0.into(), place.1.into()));
        }
        if panasonic && let Some(entry) = entries.iter().find(|e| e.tag == tag::JPEG_FROM_RAW) {
            let offset = order.long(entry.value);
            found.jpegs.push((offset.into(), entry.count.into()));
        }
        if let Some(entry) = entries.iter().find(|entry| entry.tag == tag::DIRECTORIES) {
            next.extend(named(from, entry, order)?);
        }
    }
    Ok(Some(found))
}

/// The tags of the directory at `at`, and where the one after it is.
fn directory(
    from: &mut (impl Read + Seek),
    at: u64,
    order: Order,
) -> io::Result<Option<(Vec<Entry>, u32)>> {
    let mut count = [0; 2];
    if !read_at(from, at, &mut count)? {
        return Ok(None);
    }
    let count = order.short(count);
    if count == 0 || count > TAGS {
        return Ok(None);
    }
    let mut bytes = vec![0; usize::from(count) * 12];
    if !read_at(from, at + 2, &mut bytes)? {
        return Ok(None);
    }
    let entries = bytes
        .as_chunks::<12>()
        .0
        .iter()
        .map(|b| Entry {
            tag: order.short([b[0], b[1]]),
            kind: order.short([b[2], b[3]]),
            count: order.long([b[4], b[5], b[6], b[7]]),
            value: [b[8], b[9], b[10], b[11]],
        })
        .collect();
    let mut following = [0; 4];
    let more = read_at(from, at + 2 + bytes.len() as u64, &mut following)?;
    Ok(Some((
        entries,
        if more { order.long(following) } else { 0 },
    )))
}

/// The directories a tag names.
fn named(from: &mut (impl Read + Seek), entry: &Entry, order: Order) -> io::Result<Vec<u32>> {
    if let Some(one) = entry.number(order) {
        return Ok(vec![one]);
    }
    if !matches!(entry.kind, 4 | 13) || entry.count > NAMED {
        return Ok(Vec::new());
    }
    let mut bytes = vec![0; entry.count as usize * 4];
    if !read_at(from, order.long(entry.value).into(), &mut bytes)? {
        return Ok(Vec::new());
    }
    Ok(bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|b| order.long(*b))
        .collect())
}

fn text(from: &mut (impl Read + Seek), entry: &Entry, order: Order) -> io::Result<Option<String>> {
    if entry.kind != 2 {
        return Ok(None);
    }
    let mut bytes = vec![0; entry.count.min(64) as usize];
    let length = bytes.len();
    if length <= 4 {
        bytes.copy_from_slice(&entry.value[..length]);
    } else if !read_at(from, order.long(entry.value).into(), &mut bytes)? {
        return Ok(None);
    }
    let text = String::from_utf8_lossy(&bytes);
    Ok(Some(text.trim_end_matches('\0').trim().to_string()))
}

/// The raw a file that begins with `head` is, as its own bytes say; `None` when they do not say it is one.
pub(crate) fn told(head: &[u8]) -> Option<&'static str> {
    if head.starts_with(RAF) {
        return Some(format::RAF);
    }
    match head.get(..4)? {
        b"IIU\0" => return Some(format::RW2),
        b"IIRO" | b"IIRS" | b"MMOR" => return Some(format::ORF),
        b"II*\0" if head.get(8..10) == Some(b"CR") => return Some(format::CR2),
        _ => {}
    }
    let found = directories(&mut Cursor::new(head)).ok()??;
    said(&found)
}

fn said(found: &Directories) -> Option<&'static str> {
    if found.dng {
        return Some(format::DNG);
    }
    // A finished TIFF made from a raw keeps its maker's name: the sensor's data is what makes one a raw.
    if !found.sensor {
        return None;
    }
    let make = found.make.as_deref().unwrap_or_default().to_lowercase();
    let by = [
        ("sony", format::ARW),
        ("nikon", format::NEF),
        ("pentax", format::PEF),
        ("ricoh", format::PEF),
        ("samsung", format::SRW),
        ("canon", format::CR2),
    ];
    Some(
        by.into_iter()
            .find(|(maker, _)| make.starts_with(maker))
            .map_or(format::RAW, |(_, format)| format),
    )
}

/// The raw a file named with `extension` is, by that alone.
pub(crate) fn by_extension(extension: &str) -> Option<&'static str> {
    Some(match extension {
        "dng" => format::DNG,
        "cr2" => format::CR2,
        "cr3" => format::CR3,
        "nef" => format::NEF,
        "arw" => format::ARW,
        "orf" => format::ORF,
        "rw2" => format::RW2,
        "raf" => format::RAF,
        "pef" => format::PEF,
        "srw" => format::SRW,
        _ => return None,
    })
}

/// The size a JPEG at `at` says it is, when it is one a browser draws: 8 bits a sample, not lossless.
fn jpeg_size(
    from: &mut (impl Read + Seek),
    at: u64,
    length: u64,
) -> io::Result<Option<(u32, u32)>> {
    let end = at.saturating_add(length);
    let mut start = [0; 2];
    if !read_at(from, at, &mut start)? || start != [0xff, 0xd8] {
        return Ok(None);
    }
    let mut at = at + 2;
    for _ in 0..SEGMENTS {
        let mut head = [0; 4];
        if at >= end || !read_at(from, at, &mut head)? || head[0] != 0xff {
            return Ok(None);
        }
        match head[1] {
            // A fill byte before a marker.
            0xff => {
                at += 1;
                continue;
            }
            0xc0..=0xc2 => {
                let mut frame = [0; 5];
                if !read_at(from, at + 4, &mut frame)? || frame[0] != 8 {
                    return Ok(None);
                }
                let height = u32::from(u16::from_be_bytes([frame[1], frame[2]]));
                let width = u32::from(u16::from_be_bytes([frame[3], frame[4]]));
                return Ok((width > 0 && height > 0).then_some((width, height)));
            }
            // Another way of coding a frame, or the coded data with no frame said before it.
            0xc3 | 0xc5..=0xc7 | 0xc9..=0xcb | 0xcd..=0xcf | 0xd8..=0xda => return Ok(None),
            _ => at += 2 + u64::from(u16::from_be_bytes([head[2], head[3]])),
        }
    }
    Ok(None)
}

/// What a TIFF or a raw is once its directories are read, wherever in the file they lie.
#[derive(Debug, Default)]
pub(crate) struct Looked {
    /// The raw it is; `None` for a TIFF that says it is none.
    pub format: Option<&'static str>,
    /// The largest finished JPEG in it.
    pub inner: Option<Inner>,
}

/// Looks through `from`, a TIFF or a raw, for which raw it is and the largest finished JPEG inside.
///
/// # Errors
///
/// What reading answers; a file that makes no sense holds nothing.
pub(crate) fn look(from: &mut (impl Read + Seek)) -> Result<Looked, ProviderError> {
    read(from).map_err(|e| from_io(&e))
}

fn read(from: &mut (impl Read + Seek)) -> io::Result<Looked> {
    let mut head = [0; 16];
    let raf = read_at(from, 0, &mut head)? && head == RAF;
    let (format, turn, jpegs) = if raf {
        let mut place = [0; 8];
        let there = read_at(from, RAF_JPEG, &mut place)?;
        let long = |at: usize| {
            u64::from(Order::Big.long([place[at], place[at + 1], place[at + 2], place[at + 3]]))
        };
        let jpegs = if there {
            vec![(long(0), long(4))]
        } else {
            Vec::new()
        };
        (Some(format::RAF), None, jpegs)
    } else {
        let Some(found) = directories(from)? else {
            return Ok(Looked::default());
        };
        let format = match &head[..4] {
            b"IIU\0" => Some(format::RW2),
            b"IIRO" | b"IIRS" | b"MMOR" => Some(format::ORF),
            _ if &head[8..10] == b"CR" => Some(format::CR2),
            _ => said(&found),
        };
        (format, found.turn, found.jpegs)
    };
    let mut inner: Option<Inner> = None;
    for (offset, length) in jpegs {
        if length > MAX_JPEG {
            continue;
        }
        let Some((width, height)) = jpeg_size(from, offset, length)? else {
            continue;
        };
        let pixels = |i: &Inner| u64::from(i.width) * u64::from(i.height);
        let found = Inner {
            offset,
            length,
            width,
            height,
            turn,
        };
        if inner
            .as_ref()
            .is_none_or(|had| pixels(&found) > pixels(had))
        {
            inner = Some(found);
        }
    }
    Ok(Looked { format, inner })
}

/// The bytes of `inner`.
///
/// # Errors
///
/// What reading answers.
pub(crate) fn bytes(
    from: &mut (impl Read + Seek),
    inner: &Inner,
) -> Result<Vec<u8>, ProviderError> {
    let mut bytes = Vec::new();
    from.seek(SeekFrom::Start(inner.offset))
        .and_then(|_| from.take(inner.length).read_to_end(&mut bytes))
        .map_err(|e| from_io(&e))?;
    Ok(bytes)
}

/// A reader that gives the TIFF magic number in place of a raw's own, so a reader of TIFF reads its tags.
pub(crate) struct AsTiff<R> {
    from: R,
    at: u64,
    number: [u8; 2],
}

impl<R: Read + Seek> AsTiff<R> {
    /// Reads `from`, whose first bytes are `head`.
    pub(crate) fn new(from: R, head: &[u8]) -> AsTiff<R> {
        let number = if head.starts_with(b"MM") {
            *b"\0*"
        } else {
            *b"*\0"
        };
        AsTiff {
            from,
            at: 0,
            number,
        }
    }
}

impl<R: Read> Read for AsTiff<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        // The first two bytes say the order; the next two are the number.
        let magic = if self.at < 4 { self.at as usize } else { 4 };
        let got = self.from.read(buf)?;
        for (place, byte) in (magic..4).zip(buf[..got].iter_mut()) {
            if place >= 2 {
                *byte = self.number[place - 2];
            }
        }
        self.at += got as u64;
        Ok(got)
    }
}

impl<R: Seek> Seek for AsTiff<R> {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        self.at = self.from.seek(pos)?;
        Ok(self.at)
    }
}
