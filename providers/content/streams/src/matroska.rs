//! A Matroska or WebM file read for what stands whole in it.
//!
//! `matroska-demuxer`, which the probe and the slicer read a file with, refuses a whole file for one element that
//! runs past its end, and for segment information that does not name what wrote it. [`view`] gives them the file's
//! intact parts as one file: its EBML header, then a segment of unknown size holding a seek head, `Info` written
//! anew, `Tracks` and `Chapters` as they are, the cue points that name what the file holds, and then the file's own
//! bytes from its first cluster on.
//!
//! Only the headers of the elements at the top of the segment are walked, up to the first cluster, and what the
//! file's seek head names is read where it says. No cluster is read.

use std::io::{self, Read, Seek, SeekFrom};

use areyto_api::error;
use areyto_api::guatiao::library::ProviderError;
use areyto_kit::from_io;

use crate::Short;

const EBML: u32 = 0x1a45_dfa3;
const SEGMENT: u32 = 0x1853_8067;
const SEEK_HEAD: u32 = 0x114d_9b74;
const SEEK: u32 = 0x4dbb;
const SEEK_ID: u32 = 0x53ab;
const SEEK_POSITION: u32 = 0x53ac;
const INFO: u32 = 0x1549_a966;
const TIMESTAMP_SCALE: u32 = 0x002a_d7b1;
const DURATION: u32 = 0x4489;
const TITLE: u32 = 0x7ba9;
const MUXING_APP: u32 = 0x4d80;
const WRITING_APP: u32 = 0x5741;
const TRACKS: u32 = 0x1654_ae6b;
const CHAPTERS: u32 = 0x1043_a770;
const CUES: u32 = 0x1c53_bb6b;
const CUE_POINT: u32 = 0xbb;
const CUE_TIME: u32 = 0xb3;
const CUE_TRACK_POSITIONS: u32 = 0xb7;
const CUE_TRACK: u32 = 0xf7;
const CUE_CLUSTER_POSITION: u32 = 0xf1;
const CLUSTER: u32 = 0x1f43_b675;

/// The most of an EBML header's data.
pub const MAX_EBML_HEADER: u64 = 4 * 1024;
/// The most elements at the top of a segment that are walked, runs of zeros among them.
pub const MAX_ELEMENTS: usize = 65_536;
/// The most entries of seek heads that are followed.
pub const MAX_SEEKS: usize = 256;
/// The largest seek head read.
pub const MAX_SEEK_HEAD: u64 = 1024 * 1024;
/// The largest segment information read.
pub const MAX_INFO: u64 = 1024 * 1024;
/// The largest list of tracks read.
pub const MAX_TRACKS: u64 = 16 * 1024 * 1024;
/// The largest list of chapters read; a larger one is left out.
pub const MAX_CHAPTERS: u64 = 16 * 1024 * 1024;
/// The most of the cues read; the points past it are left out.
pub const MAX_CUES: u64 = 16 * 1024 * 1024;
/// What a cluster must have of itself in the file for a cue to name it.
const CLUSTER_HEAD: u64 = 64;
/// An element's header at its longest.
const HEADER: usize = 12;
/// A size that says "unknown", as it is written in eight bytes.
const UNKNOWN_SIZE: [u8; 8] = [0x01, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff];

/// What of a file goes into its view beside its tracks and clusters.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Wanted {
    /// Its chapters, when they stand whole.
    pub chapters: bool,
    /// Its cue points, those that name a cluster the file holds.
    pub cues: bool,
    /// The file's own bytes from its first cluster on. Without them one empty cluster stands there, and the view is no
    /// larger than what was made of the file's parts.
    pub clusters: bool,
}

/// An element's header.
#[derive(Debug, Clone, Copy)]
struct Element {
    id: u32,
    at: u64,
    data: u64,
    /// None for a size that says "unknown".
    size: Option<u64>,
}

impl Element {
    fn end(&self) -> Option<u64> {
        self.data.checked_add(self.size?)
    }
}

/// A variable-length number at the start of `bytes`: its value (none for a size of all ones) and its width. An id
/// keeps its marker.
fn vint(bytes: &[u8], most: usize, id: bool) -> Option<(Option<u64>, usize)> {
    let first = *bytes.first()?;
    let width = first.leading_zeros() as usize + 1;
    if width > most {
        return None;
    }
    let rest = bytes.get(1..width)?;
    let mask = (0xff_u16 >> width) as u8;
    let mut value = u64::from(if id { first } else { first & mask });
    for byte in rest {
        value = value << 8 | u64::from(*byte);
    }
    let unknown = !id && first & mask == mask && rest.iter().all(|byte| *byte == 0xff);
    Some(((!unknown).then_some(value), width))
}

/// The header at the start of `bytes`, which stand at `at`.
fn header(bytes: &[u8], at: u64) -> Option<Element> {
    let (id, id_width) = vint(bytes, 4, true)?;
    let (size, size_width) = vint(bytes.get(id_width..)?, 8, false)?;
    Some(Element {
        id: u32::try_from(id?).ok()?,
        at,
        data: at.checked_add((id_width + size_width) as u64)?,
        size,
    })
}

/// The element at `at` of a list's bytes, when it stands whole in them: its id, its data and where the next begins.
fn child(body: &[u8], at: usize) -> Option<(u32, &[u8], usize)> {
    let element = header(body.get(at..)?, at as u64)?;
    let data = usize::try_from(element.data).ok()?;
    let end = usize::try_from(element.end()?).ok()?;
    Some((element.id, body.get(data..end)?, end))
}

/// The elements of a list's bytes, up to the first that does not stand whole in them.
fn children(body: &[u8]) -> impl Iterator<Item = (u32, &[u8])> {
    let mut at = 0;
    core::iter::from_fn(move || {
        let (id, data, next) = child(body, at)?;
        at = next;
        Some((id, data))
    })
}

fn unsigned(data: &[u8]) -> Option<u64> {
    (data.len() <= 8).then(|| {
        data.iter()
            .fold(0, |value, byte| value << 8 | u64::from(*byte))
    })
}

/// An element of `id` holding `body`, its size written in eight bytes.
fn made(id: u32, body: &[u8]) -> Vec<u8> {
    let id = id.to_be_bytes();
    let skip = id.iter().take_while(|byte| **byte == 0).count();
    let size = (body.len() as u64 | 1 << 56).to_be_bytes();
    [&id[skip..], &size, body].concat()
}

/// Up to [`HEADER`] bytes of the file at `at`.
fn peek<R: Read + Seek>(file: &mut R, at: u64) -> io::Result<([u8; HEADER], usize)> {
    let mut head = [0; HEADER];
    let mut got = 0;
    file.seek(SeekFrom::Start(at))?;
    while got < HEADER {
        match file.read(&mut head[got..])? {
            0 => break,
            n => got += n,
        }
    }
    Ok((head, got))
}

fn element<R: Read + Seek>(file: &mut R, at: u64) -> io::Result<Option<Element>> {
    let (head, got) = peek(file, at)?;
    Ok(header(&head[..got], at))
}

/// The file's bytes from `from` to `to`, which the caller has bounded by the file's length.
fn bytes<R: Read + Seek>(file: &mut R, from: u64, to: u64) -> io::Result<Vec<u8>> {
    let length = usize::try_from(to.saturating_sub(from)).map_err(io::Error::other)?;
    let mut bytes = vec![0; length];
    file.seek(SeekFrom::Start(from))?;
    file.read_exact(&mut bytes)?;
    Ok(bytes)
}

/// Where the EBML header ends, and the segment that follows it.
fn segment<R: Read + Seek>(file: &mut R, length: u64) -> io::Result<Option<(u64, Element)>> {
    let Some(ebml) = element(file, 0)? else {
        return Ok(None);
    };
    let small = ebml.size.is_some_and(|size| size <= MAX_EBML_HEADER);
    let Some(end) = ebml
        .end()
        .filter(|end| ebml.id == EBML && small && *end <= length)
    else {
        return Ok(None);
    };
    Ok(element(file, end)?
        .filter(|segment| segment.id == SEGMENT)
        .map(|segment| (end, segment)))
}

fn short_of(segment: &Element, length: u64) -> Option<Short> {
    segment
        .end()
        .filter(|said| *said > length)
        .map(|said| Short { said, has: length })
}

/// Whether the file is shorter than its segment says it is. `None` as well for a segment of unknown size and for
/// what does not begin as a Matroska file does.
///
/// # Errors
///
/// The file could not be read.
pub fn short<R: Read + Seek>(file: &mut R) -> io::Result<Option<Short>> {
    let length = file.seek(SeekFrom::End(0))?;
    Ok(segment(file, length)?.and_then(|(_, segment)| short_of(&segment, length)))
}

/// Where the elements a view is made of begin.
#[derive(Default)]
struct Found {
    info: Option<Element>,
    tracks: Option<Element>,
    chapters: Option<Element>,
    cues: Option<Element>,
    cluster: Option<u64>,
}

impl Found {
    fn take(&mut self, element: Element) {
        let place = match element.id {
            INFO => &mut self.info,
            TRACKS => &mut self.tracks,
            CHAPTERS => &mut self.chapters,
            CUES => &mut self.cues,
            CLUSTER => {
                self.cluster.get_or_insert(element.at);
                return;
            }
            _ => return,
        };
        place.get_or_insert(element);
    }

    fn has(&self, id: u32) -> bool {
        match id {
            INFO => self.info.is_some(),
            TRACKS => self.tracks.is_some(),
            CHAPTERS => self.chapters.is_some(),
            CUES => self.cues.is_some(),
            CLUSTER => self.cluster.is_some(),
            _ => true,
        }
    }
}

/// What a seek head names, as `(id, position in the segment's data)`; nothing for one that does not stand whole.
fn seeks<R: Read + Seek>(
    file: &mut R,
    head: &Element,
    length: u64,
    into: &mut Vec<(u32, u64)>,
) -> io::Result<()> {
    let whole = head.size.is_some_and(|size| size <= MAX_SEEK_HEAD);
    let Some(end) = head.end().filter(|end| whole && *end <= length) else {
        return Ok(());
    };
    let body = bytes(file, head.data, end)?;
    for (_, seek) in children(&body).filter(|(id, _)| *id == SEEK) {
        if into.len() >= MAX_SEEKS {
            break;
        }
        let (mut id, mut position) = (None, None);
        for (field, data) in children(seek) {
            match field {
                SEEK_ID => id = unsigned(data).and_then(|id| u32::try_from(id).ok()),
                SEEK_POSITION => position = unsigned(data),
                _ => {}
            }
        }
        if let (Some(id), Some(position)) = (id, position) {
            into.push((id, position));
        }
    }
    Ok(())
}

/// The elements at the top of the segment: walked to the first cluster, then where its seek heads say.
fn find<R: Read + Seek>(file: &mut R, data: u64, end: u64, length: u64) -> io::Result<Found> {
    let mut found = Found::default();
    let mut named = Vec::new();
    let mut at = data;
    for _ in 0..MAX_ELEMENTS {
        if at >= end {
            break;
        }
        let (head, got) = peek(file, at)?;
        // Zeros between elements are padding.
        let zeros = head[..got].iter().take_while(|byte| **byte == 0).count();
        if zeros > 0 {
            at += zeros as u64;
            continue;
        }
        let Some(element) = header(&head[..got], at) else {
            break;
        };
        found.take(element);
        if element.id == SEEK_HEAD {
            seeks(file, &element, length, &mut named)?;
        }
        if element.id == CLUSTER && found.info.is_some() && found.tracks.is_some() {
            break;
        }
        match element.end() {
            Some(next) if next <= end => at = next,
            _ => break,
        }
    }
    // A seek head may name another, which names what stands at the file's end.
    let further: Vec<u64> = named
        .iter()
        .filter(|(id, _)| *id == SEEK_HEAD)
        .filter_map(|(_, position)| data.checked_add(*position))
        .take(2)
        .collect();
    for at in further {
        if at < length
            && let Some(head) = element(file, at)?.filter(|head| head.id == SEEK_HEAD)
        {
            seeks(file, &head, length, &mut named)?;
        }
    }
    for (id, position) in named {
        if found.has(id) {
            continue;
        }
        if let Some(at) = data.checked_add(position).filter(|at| *at < end)
            && let Some(element) = element(file, at)?.filter(|element| element.id == id)
        {
            found.take(element);
        }
    }
    Ok(found)
}

/// The whole of a list, header and all; else why it is not read.
fn whole<R: Read + Seek>(
    file: &mut R,
    found: Option<Element>,
    length: u64,
    most: u64,
    what: &str,
) -> Result<(Element, Vec<u8>), Unread> {
    let element = found.ok_or_else(|| Unread::Not(format!("it has no {what}")))?;
    let end = element
        .end()
        .filter(|end| *end <= length)
        .ok_or_else(|| Unread::Not(format!("its {what} runs past its end")))?;
    if end - element.data > most {
        return Err(Unread::Not(format!("its {what} is over {most} bytes")));
    }
    Ok((element, bytes(file, element.at, end)?))
}

enum Unread {
    Io(io::Error),
    Not(String),
}

impl From<io::Error> for Unread {
    fn from(why: io::Error) -> Unread {
        Unread::Io(why)
    }
}

/// The segment information anew: its clock, length and title, and the two names the demuxer asks for.
fn info_anew(element: &Element, whole: &[u8]) -> Result<Vec<u8>, Unread> {
    let damaged = || Unread::Not("its segment information is damaged".to_string());
    let header = usize::try_from(element.data - element.at).map_err(|_| damaged())?;
    let body = whole.get(header..).ok_or_else(damaged)?;
    let mut anew = Vec::new();
    let mut at = 0;
    while at < body.len() {
        let (id, data, next) = child(body, at).ok_or_else(damaged)?;
        match id {
            TIMESTAMP_SCALE | DURATION => anew.extend_from_slice(&body[at..next]),
            TITLE => anew.extend(made(TITLE, String::from_utf8_lossy(data).as_bytes())),
            _ => {}
        }
        at = next;
    }
    anew.extend(made(MUXING_APP, &[]));
    anew.extend(made(WRITING_APP, &[]));
    Ok(made(INFO, &anew))
}

/// A cue: a time on the file's clock, a track, and where its cluster begins in the file.
struct Cue {
    time: u64,
    track: u64,
    cluster: u64,
}

/// The cue points that stand whole in what the file has of its cues, and name a cluster it holds.
fn cues<R: Read + Seek>(
    file: &mut R,
    element: &Element,
    data: u64,
    first: u64,
    length: u64,
) -> io::Result<Vec<Cue>> {
    let to = element
        .end()
        .unwrap_or(length)
        .min(length)
        .min(element.data.saturating_add(MAX_CUES));
    let body = bytes(file, element.data.min(to), to)?;
    let mut found = Vec::new();
    for (_, point) in children(&body).filter(|(id, _)| *id == CUE_POINT) {
        let mut time = None;
        for (field, value) in children(point) {
            if field == CUE_TIME {
                time = unsigned(value);
                continue;
            }
            if field != CUE_TRACK_POSITIONS {
                continue;
            }
            let (mut track, mut cluster) = (None, None);
            for (part, value) in children(value) {
                match part {
                    CUE_TRACK => track = unsigned(value),
                    CUE_CLUSTER_POSITION => cluster = unsigned(value),
                    _ => {}
                }
            }
            let cluster = cluster
                .and_then(|position| data.checked_add(position))
                .filter(|at| *at >= first && at.saturating_add(CLUSTER_HEAD) <= length);
            if let (Some(time), Some(track), Some(cluster)) = (time, track, cluster) {
                found.push(Cue {
                    time,
                    track,
                    cluster,
                });
            }
        }
    }
    Ok(found)
}

/// The cues anew, the clusters' places counted from `data` in the view, where the file's `first` cluster stands at
/// `tail`.
fn cues_anew(found: &[Cue], first: u64, tail: u64, data: u64) -> Vec<u8> {
    let number = |id, value: u64| made(id, &value.to_be_bytes());
    let points: Vec<u8> = found
        .iter()
        .flat_map(|cue| {
            let place = (tail + (cue.cluster - first)).saturating_sub(data);
            let positions = [
                number(CUE_TRACK, cue.track),
                number(CUE_CLUSTER_POSITION, place),
            ]
            .concat();
            let point = [
                number(CUE_TIME, cue.time),
                made(CUE_TRACK_POSITIONS, &positions),
            ]
            .concat();
            made(CUE_POINT, &point)
        })
        .collect();
    made(CUES, &points)
}

fn seek_head(entries: &[(u32, u64)]) -> Vec<u8> {
    let entries: Vec<u8> = entries
        .iter()
        .flat_map(|(id, position)| {
            let entry = [
                made(SEEK_ID, &id.to_be_bytes()),
                made(SEEK_POSITION, &position.to_be_bytes()),
            ]
            .concat();
            made(SEEK, &entry)
        })
        .collect();
    made(SEEK_HEAD, &entries)
}

/// The intact parts of a Matroska file, read as one file.
#[derive(Debug)]
pub struct View<R> {
    /// What is made of its parts, before its clusters.
    head: Vec<u8>,
    file: R,
    /// Where its clusters begin in it, and how many of its bytes follow.
    from: u64,
    rest: u64,
    at: u64,
    /// Where the file is, when the last read left it known.
    there: Option<u64>,
    short: Option<Short>,
}

impl<R> View<R> {
    /// The file's shortfall, when it is shorter than it says.
    pub fn short(&self) -> Option<Short> {
        self.short
    }

    fn length(&self) -> u64 {
        self.head.len() as u64 + self.rest
    }
}

impl<R: Read + Seek> Read for View<R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let made = self.head.len() as u64;
        if self.at < made {
            let n = (&self.head[self.at as usize..]).read(buffer)?;
            self.at += n as u64;
            return Ok(n);
        }
        let into = self.at - made;
        let left = self.rest.saturating_sub(into);
        let most = usize::try_from(left).map_or(buffer.len(), |left| left.min(buffer.len()));
        if most == 0 {
            return Ok(0);
        }
        let want = self.from + into;
        if self.there != Some(want) {
            self.file.seek(SeekFrom::Start(want))?;
        }
        self.there = None;
        let n = self.file.read(&mut buffer[..most])?;
        self.there = Some(want + n as u64);
        self.at += n as u64;
        Ok(n)
    }
}

impl<R: Read + Seek> Seek for View<R> {
    fn seek(&mut self, position: SeekFrom) -> io::Result<u64> {
        let to = match position {
            SeekFrom::Start(to) => Some(to),
            SeekFrom::Current(by) => self.at.checked_add_signed(by),
            SeekFrom::End(by) => self.length().checked_add_signed(by),
        };
        self.at = to.ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?;
        Ok(self.at)
    }
}

fn parts<R: Read + Seek>(mut file: R, wanted: Wanted) -> Result<View<R>, (Unread, Option<Short>)> {
    let length = file
        .seek(SeekFrom::End(0))
        .map_err(|why| (Unread::Io(why), None))?;
    let (ebml_end, segment) = segment(&mut file, length)
        .map_err(|why| (Unread::Io(why), None))?
        .ok_or_else(|| {
            let why = "no segment follows an EBML header".to_string();
            (Unread::Not(why), None)
        })?;
    let short = short_of(&segment, length);
    build(file, wanted, ebml_end, &segment, length, short).map_err(|why| (why, short))
}

fn build<R: Read + Seek>(
    mut file: R,
    wanted: Wanted,
    ebml_end: u64,
    segment: &Element,
    length: u64,
    short: Option<Short>,
) -> Result<View<R>, Unread> {
    let data = segment.data;
    let end = segment.end().map_or(length, |said| said.min(length));
    let found = find(&mut file, data, end, length)?;
    let (element, whole_info) = whole(&mut file, found.info, length, MAX_INFO, "information")?;
    let info = info_anew(&element, &whole_info)?;
    let (_, tracks) = whole(
        &mut file,
        found.tracks,
        length,
        MAX_TRACKS,
        "list of tracks",
    )?;
    // Chapters that are not all there cost nothing else.
    let chapters = match wanted.chapters {
        true => match whole(&mut file, found.chapters, length, MAX_CHAPTERS, "chapters") {
            Ok((_, chapters)) => Some(chapters),
            Err(Unread::Io(why)) => return Err(Unread::Io(why)),
            Err(Unread::Not(_)) => None,
        },
        false => None,
    };
    let cut = short.is_some() || segment.size.is_none();
    let end = match wanted.clusters && cut {
        true => drawn_back(&mut file, end)?,
        false => end,
    };
    let first = found.cluster.filter(|at| wanted.clusters && *at < end);
    let points = match (wanted.cues, found.cues, first) {
        (true, Some(element), Some(first)) => cues(&mut file, &element, data, first, length)?,
        _ => Vec::new(),
    };

    let mut head = bytes(&mut file, 0, ebml_end)?;
    head.extend(SEGMENT.to_be_bytes());
    head.extend(UNKNOWN_SIZE);
    let new_data = head.len() as u64;

    let mut ids = vec![INFO, TRACKS];
    ids.extend(chapters.as_ref().map(|_| CHAPTERS));
    ids.extend((!points.is_empty()).then_some(CUES));
    ids.push(CLUSTER);
    // The sizes of the seek head and the cues do not depend on the places they name.
    let blank: Vec<_> = ids.iter().map(|id| (*id, 0)).collect();
    let seeks_length = seek_head(&blank).len() as u64;
    let info_at = seeks_length;
    let tracks_at = info_at + info.len() as u64;
    let chapters_at = tracks_at + tracks.len() as u64;
    let cues_at = chapters_at + chapters.as_ref().map_or(0, |c| c.len() as u64);
    let cues_length = match points.is_empty() {
        true => 0,
        false => cues_anew(&points, first.unwrap_or(0), new_data, new_data).len() as u64,
    };
    let cluster_at = cues_at + cues_length;
    let places: Vec<_> = ids
        .iter()
        .map(|id| {
            let at = match *id {
                INFO => info_at,
                TRACKS => tracks_at,
                CHAPTERS => chapters_at,
                CUES => cues_at,
                _ => cluster_at,
            };
            (*id, at)
        })
        .collect();
    head.extend(seek_head(&places));
    head.extend(info);
    head.extend(tracks);
    head.extend(chapters.unwrap_or_default());
    let tail = new_data + cluster_at;
    if let Some(first) = first.filter(|_| !points.is_empty()) {
        head.extend(cues_anew(&points, first, tail, new_data));
    }
    // The demuxer asks for a cluster: with none of the file's, an empty one.
    if first.is_none() {
        head.extend(made(CLUSTER, &[]));
    }
    Ok(View {
        head,
        file,
        from: first.unwrap_or(0),
        rest: first.map_or(0, |first| end - first),
        at: 0,
        there: None,
        short,
    })
}

/// `end`, the end of a cut file, drawn back over a cluster it leaves too little of to read: the slicer fails on one
/// cut in its header or its first block's.
fn drawn_back<R: Read + Seek>(file: &mut R, end: u64) -> io::Result<u64> {
    let from = end.saturating_sub(CLUSTER_HEAD - 1);
    let tail = bytes(file, from, end)?;
    let id = CLUSTER.to_be_bytes();
    let begun = (0..tail.len()).find(|at| {
        let rest = &tail[*at..];
        let held = rest.len().min(id.len());
        rest[..held] == id[..held]
    });
    Ok(begun.map_or(end, |at| from + at as u64))
}

/// The view of `file`: what stands whole in it, as `wanted` says. It is a Matroska file the demuxer reads though the
/// file is cut in its clusters or in what follows them, or its segment information names no writer.
///
/// # Errors
///
/// Bad value for a file whose segment information or tracks do not stand whole; the file's own errors.
pub fn view<R: Read + Seek>(file: R, wanted: Wanted) -> Result<View<R>, ProviderError> {
    parts(file, wanted).map_err(|(why, short)| match why {
        Unread::Io(why) => from_io(&why),
        Unread::Not(why) => {
            let cut = short.map_or_else(String::new, |short| format!("; {short}"));
            error::bad_value(&format!("not a Matroska file this can read: {why}{cut}"))
        }
    })
}
