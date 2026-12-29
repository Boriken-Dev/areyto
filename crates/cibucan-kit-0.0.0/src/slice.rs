//! An input that begins in the middle: a file read as a valid stream from a time on.
//!
//! **Matroska and WebM** ([`matroska`]): given the file (`Read + Seek`) and a time, a reader of a valid Matroska
//! stream: its EBML header, its segment (of unknown size, as a stream's is), its `Info` and `Tracks` as they are, then
//! its clusters from the one the cue at or before that time points at, to the end of the segment. With it, the time on
//! the item's clock of the stream's first picture: what a conversion is told its input begins at. The clusters keep
//! their own times, so the stream says the item's clock by itself as well. Without cues, a cluster is found by looking
//! forward from an estimate made by the duration, halving the stretch looked in, a bounded number of times; and the
//! last cluster at or before the time whose first picture a decoder can begin at is taken where one is seen.
//!
//! **MP4** ([`mp4`]): its samples are found through tables in one box that covers the whole file, so a stream from
//! the middle is a fragmented MP4 rewritten from them: `ftyp`, a `moov` with the tracks as they are and `mvex`, then
//! `moof` and `mdat` of about two seconds each, from the last picture a decoder can begin at, at or before the time.
//! The samples keep their times on the item's clock, edit lists counted in. A file already fragmented is copied from
//! the fragment at or before the time.
//!
//! [`between`] ends such a stream as well, for a reader of a short stretch: a subtitle track of half a minute, say.
//!
//! [`places`] says beforehand every time a stream of the file can begin at exactly with its picture, from its cues or its
//! tables, without reading the film.
//!
//! `matroska-demuxer` reads the tracks, the scale of the clock and the duration; where the elements lie in the file,
//! which it does not say, is read here by walking them.

use alloc::string::String;
use alloc::vec::Vec;
use core::fmt;
use std::io::{self, Cursor, Read, Seek, SeekFrom};

use matroska_demuxer::{MatroskaFile, TrackType};

mod mp4;

const EBML: u32 = 0x1A45_DFA3;
const SEGMENT: u32 = 0x1853_8067;
const SEEK_HEAD: u32 = 0x114D_9B74;
const SEEK: u32 = 0x4DBB;
const SEEK_ID: u32 = 0x53AB;
const SEEK_POSITION: u32 = 0x53AC;
const INFO: u32 = 0x1549_A966;
const TRACKS: u32 = 0x1654_AE6B;
const CUES: u32 = 0x1C53_BB6B;
const CUE_POINT: u32 = 0xBB;
const CUE_TIME: u32 = 0xB3;
const CUE_TRACK_POSITIONS: u32 = 0xB7;
const CUE_TRACK: u32 = 0xF7;
const CUE_CLUSTER_POSITION: u32 = 0xF1;
const CLUSTER: u32 = 0x1F43_B675;
const TIMESTAMP: u32 = 0xE7;
const SIMPLE_BLOCK: u32 = 0xA3;
const BLOCK_GROUP: u32 = 0xA0;
const BLOCK: u32 = 0xA1;
const REFERENCE_BLOCK: u32 = 0xFB;

/// A size that says "unknown": the element runs until something that cannot be in it.
const UNKNOWN_SIZE: u64 = (1 << 56) - 1;
/// The most read of an element kept whole (`Info`, `Tracks`, `Cues`, `SeekHead`).
const KEPT_BYTES: u64 = 64 * 1024 * 1024;
/// How far forward a cluster is looked for from a guess, in bytes.
const LOOK_BYTES: u64 = 8 * 1024 * 1024;
/// How many guesses a file without cues is given.
const GUESSES: u32 = 48;
/// How many clusters are walked forward from the last guess.
const WALKED: u32 = 4096;
/// How many elements of a cluster are looked at for the picture its cue names.
const CLUSTER_ELEMENTS: usize = 65_536;

/// Why a file is not sliced.
#[derive(Debug)]
#[non_exhaustive]
pub enum SliceError {
    /// The file could not be read.
    Io(io::Error),
    /// It is not a Matroska file this reads: what is wrong, in words.
    NotMatroska(String),
    /// It is not an MP4 this reads: what is wrong, in words.
    NotMp4(String),
    /// No cluster was found at or before the time, within the bounds of looking.
    NoCluster,
}

impl fmt::Display for SliceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SliceError::Io(why) => write!(f, "the file could not be read: {why}"),
            SliceError::NotMatroska(why) => write!(f, "not a Matroska file this reads: {why}"),
            SliceError::NotMp4(why) => write!(f, "not an MP4 file this reads: {why}"),
            SliceError::NoCluster => f.write_str("no cluster was found at or before the time"),
        }
    }
}

impl core::error::Error for SliceError {}

impl From<io::Error> for SliceError {
    fn from(why: io::Error) -> SliceError {
        SliceError::Io(why)
    }
}

/// A file read as a stream from a time on.
#[derive(Debug)]
pub struct Slice<R> {
    begins_at_ms: u64,
    body: Body<R>,
}

/// What a slice reads: bytes made first, then the file's own; or fragments made from an MP4's tables.
#[derive(Debug)]
enum Body<R> {
    Copy {
        prologue: Cursor<Vec<u8>>,
        rest: io::Take<R>,
    },
    Fragments(alloc::boxed::Box<mp4::Fragments<R>>),
}

impl<R> Slice<R> {
    /// Where on the item's clock the stream begins, in milliseconds: the time of its first picture, else (sound
    /// alone) of its first cluster or sample. Other tracks may begin a little before it.
    pub fn begins_at_ms(&self) -> u64 {
        self.begins_at_ms
    }
}

impl<R: Read + Seek> Read for Slice<R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        match &mut self.body {
            Body::Copy { prologue, rest } => {
                let read = prologue.read(buffer)?;
                if read > 0 {
                    return Ok(read);
                }
                rest.read(buffer)
            }
            Body::Fragments(fragments) => fragments.read(buffer),
        }
    }
}

/// Opens `file` as a stream from `at_ms` on, whatever it is: an MP4 by its boxes, else Matroska.
///
/// # Errors
///
/// [`SliceError`].
pub fn open<R: Read + Seek>(file: R, at_ms: u64) -> Result<Slice<R>, SliceError> {
    whatever(file, at_ms, None)
}

/// As [`open`], with an end: everything the file holds in order up to `until_ms` is in the stream, and what comes with
/// it, to the first cluster or fragment that begins after `until_ms`. Never less than the cluster or fragment it
/// begins with; a file whose clusters cannot be followed that far is given to its end.
///
/// # Errors
///
/// [`SliceError`].
pub fn between<R: Read + Seek>(file: R, at_ms: u64, until_ms: u64) -> Result<Slice<R>, SliceError> {
    whatever(file, at_ms, Some(until_ms))
}

fn whatever<R: Read + Seek>(
    mut file: R,
    at_ms: u64,
    until_ms: Option<u64>,
) -> Result<Slice<R>, SliceError> {
    let mut head = [0u8; 12];
    file.seek(SeekFrom::Start(0))?;
    let got = read_up_to(&mut file, &mut head)?;
    if mp4::looks_like(&head[..got]) {
        let (begins_at_ms, body) = mp4::open(file, at_ms, until_ms)?;
        return Ok(Slice { begins_at_ms, body });
    }
    matroska_until(file, at_ms, until_ms)
}

/// Whether `file` is an MP4 whose `moov` comes after its media (`mdat`): read as a stream, nothing in it can be
/// placed until its end, so it is read through [`open`] at 0. The file is left at its beginning.
///
/// # Errors
///
/// [`SliceError::Io`], or [`SliceError::NotMp4`] for boxes that do not hold together.
pub fn moov_last<R: Read + Seek>(file: &mut R) -> Result<bool, SliceError> {
    let mut head = [0u8; 12];
    file.seek(SeekFrom::Start(0))?;
    let got = read_up_to(file, &mut head)?;
    let last = mp4::looks_like(&head[..got]) && mp4::moov_after_media(file)?;
    file.seek(SeekFrom::Start(0))?;
    Ok(last)
}

/// Opens an MP4 `file` as a fragmented MP4 from the last sync picture at or before `at_ms`.
///
/// # Errors
///
/// [`SliceError`].
pub fn mp4<R: Read + Seek>(file: R, at_ms: u64) -> Result<Slice<R>, SliceError> {
    let (begins_at_ms, body) = mp4::open(file, at_ms, None)?;
    Ok(Slice { begins_at_ms, body })
}

/// Every time a stream of a file can begin at exactly, and how long the file is.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Places {
    /// How long it lasts in milliseconds, when it says.
    pub duration_ms: Option<u64>,
    /// The times of its picture a decoder can begin at, in milliseconds on the item's clock, in order, each once:
    /// given one, [`open`] begins there exactly. Empty for a file without a picture, whose sound can begin anywhere,
    /// and for one that does not say where they are (a Matroska file without cues).
    pub begins_ms: Vec<u64>,
}

/// Where `file` can be begun exactly: a Matroska file by its cues, an MP4 by its tables or its fragments' heads. The
/// film itself is not read.
///
/// # Errors
///
/// [`SliceError`], as [`open`].
pub fn places<R: Read + Seek>(mut file: R) -> Result<Places, SliceError> {
    let mut head = [0u8; 12];
    file.seek(SeekFrom::Start(0))?;
    let got = read_up_to(&mut file, &mut head)?;
    let mut found = if mp4::looks_like(&head[..got]) {
        mp4::places(&mut file)?
    } else {
        let head = Head::of(&mut file)?;
        let picture = head.picture;
        Places {
            duration_ms: head.duration.map(|units| head.millis(units)),
            begins_ms: head
                .cues
                .iter()
                .filter(|point| Some(point.track) == picture)
                .map(|point| head.millis(point.time))
                .collect(),
        }
    };
    found.begins_ms.sort_unstable();
    found.begins_ms.dedup();
    Ok(found)
}

/// What a Matroska file says before its clusters, and its cues.
struct Head {
    /// The bytes a stream from any cluster begins with.
    prologue: Vec<u8>,
    /// Nanoseconds in a unit of its clock.
    scale: u64,
    /// How long it is, in units of its clock.
    duration: Option<u64>,
    /// The number of its first picture track.
    picture: Option<u64>,
    length: u64,
    /// Where the segment's data begins and ends.
    data: u64,
    end: u64,
    first_cluster: u64,
    /// In the order of their times.
    cues: Vec<CuePoint>,
}

impl Head {
    fn of<R: Read + Seek>(file: &mut R) -> Result<Head, SliceError> {
        file.seek(SeekFrom::Start(0))?;
        let (scale, duration, picture) = {
            let read = MatroskaFile::open(&mut *file)
                .map_err(|why| SliceError::NotMatroska(alloc::format!("{why}")))?;
            let picture = read
                .tracks()
                .iter()
                .find(|track| track.track_type() == TrackType::Video)
                .map(|track| track.track_number().get());
            (
                read.info().timestamp_scale().get(),
                read.info().duration(),
                picture,
            )
        };
        let length = file.seek(SeekFrom::End(0))?;
        let mut walk = Walk { file, length };

        let mut prologue = Vec::new();
        let ebml = walk.element(0)?;
        if ebml.id != EBML {
            return Err(SliceError::NotMatroska(
                "it does not begin with an EBML header".into(),
            ));
        }
        prologue.extend(walk.bytes(0, ebml.end())?);
        let segment = walk.element(ebml.end())?;
        if segment.id != SEGMENT {
            return Err(SliceError::NotMatroska(
                "no segment follows its header".into(),
            ));
        }
        let data = segment.data;
        let end = if segment.size == UNKNOWN_SIZE {
            length
        } else {
            data.saturating_add(segment.size).min(length)
        };
        prologue.extend(id_bytes(SEGMENT));
        prologue.extend(UNKNOWN_SIZE_BYTES);

        let mut cues_at = None;
        let mut cues = None;
        let mut first_cluster = None;
        let mut at = data;
        while at < end {
            let element = walk.element(at)?;
            match element.id {
                INFO | TRACKS => prologue.extend(walk.bytes(at, element.end())?),
                SEEK_HEAD => {
                    cues_at = cues_at.or(walk
                        .cues_position(&element)?
                        .map(|relative| data.saturating_add(relative)))
                }
                CUES => cues = Some(walk.cues(&element)?),
                CLUSTER => {
                    first_cluster = Some(at);
                    break;
                }
                _ => {}
            }
            if element.size == UNKNOWN_SIZE {
                return Err(SliceError::NotMatroska(
                    "an element before the clusters has no size".into(),
                ));
            }
            at = element.end();
        }
        let first_cluster = first_cluster.ok_or(SliceError::NoCluster)?;
        if cues.is_none()
            && let Some(position) = cues_at
            && position < end
        {
            let element = walk.element(position)?;
            if element.id == CUES {
                cues = Some(walk.cues(&element)?);
            }
        }
        Ok(Head {
            prologue,
            scale,
            duration: duration.map(|units| units as u64),
            picture,
            length,
            data,
            end,
            first_cluster,
            cues: cues.unwrap_or_default(),
        })
    }

    /// `units` of the file's clock in milliseconds.
    fn millis(&self, units: u64) -> u64 {
        u64::try_from(u128::from(units) * u128::from(self.scale) / 1_000_000).unwrap_or(u64::MAX)
    }

    /// The cue to begin at for `at_ms`: the last at or before it, of the picture's where it has any.
    fn cue_at(&self, at_ms: u64) -> Option<CuePoint> {
        let of_picture = |point: &&CuePoint| self.picture.is_none_or(|track| point.track == track);
        let any = !self.cues.iter().any(|point| of_picture(&point));
        let mut usable = self.cues.iter().filter(|point| any || of_picture(point));
        let first = usable.clone().next();
        usable
            .rfind(|point| self.millis(point.time) <= at_ms)
            .or(first)
            .copied()
    }
}

/// Opens a Matroska `file` as a stream from the picture the cue at or before `at_ms` names, or without cues from the
/// cluster at or before it. Where other blocks come before that picture in its cluster, the stream begins with the
/// picture all the same: what came before it is left out but for what the other tracks have from its time on.
///
/// # Errors
///
/// [`SliceError`].
pub fn matroska<R: Read + Seek>(file: R, at_ms: u64) -> Result<Slice<R>, SliceError> {
    matroska_until(file, at_ms, None)
}

fn matroska_until<R: Read + Seek>(
    mut file: R,
    at_ms: u64,
    until_ms: Option<u64>,
) -> Result<Slice<R>, SliceError> {
    let mut head = Head::of(&mut file)?;
    let cue = head.cue_at(at_ms);
    let mut walk = Walk {
        file: &mut file,
        length: head.length,
    };
    let chosen = match cue {
        Some(point) => head.data.saturating_add(point.cluster),
        None => {
            let target = u128::from(at_ms) * 1_000_000 / u128::from(head.scale);
            let target = u64::try_from(target).unwrap_or(u64::MAX);
            walk.search(
                head.first_cluster,
                head.end,
                target,
                head.duration,
                head.picture,
            )?
        }
    };
    let cluster = walk.element(chosen)?;
    if cluster.id != CLUSTER {
        return Err(SliceError::NotMatroska(
            "a cue does not point at a cluster".into(),
        ));
    }
    let time = walk.cluster_time(&cluster)?.ok_or(SliceError::NoCluster)?;
    let named = match (cue, head.picture) {
        (Some(point), Some(track)) if point.track == track => {
            walk.named(&cluster, time, track, point.time)?
        }
        _ => None,
    };
    let (time, from) = match named {
        // The picture is where the cue says: the stream begins with it.
        Some(named) => {
            let from = match named.first {
                true => chosen,
                false => {
                    let after = named.block.end();
                    head.prologue
                        .extend(walk.cluster_from(&cluster, time, &named)?);
                    after
                }
            };
            (named.time, from)
        }
        // A sound may stand before the cluster's first picture: the stream begins where that picture is.
        None => match head.picture {
            Some(track) => (
                walk.first_of(&cluster, time, track)?.unwrap_or(time),
                chosen,
            ),
            None => (time, chosen),
        },
    };
    let begins_at_ms = head.millis(time);
    let end = match until_ms {
        None => head.end,
        Some(until_ms) => {
            // From the last cue by then, so only the clusters after it are walked.
            let near = head
                .cues
                .iter()
                .rfind(|point| head.millis(point.time) <= until_ms)
                .map(|point| head.data.saturating_add(point.cluster));
            let from = near.unwrap_or(chosen).max(chosen);
            walk.cluster_past(from, chosen, head.end, |time| head.millis(time) > until_ms)?
        }
    };
    file.seek(SeekFrom::Start(from))?;
    Ok(Slice {
        begins_at_ms,
        body: Body::Copy {
            prologue: Cursor::new(head.prologue),
            rest: file.take(end.saturating_sub(from)),
        },
    })
}

/// The picture a cue names, in its cluster.
struct Named {
    /// Its block, or the group its block is in.
    block: Element,
    /// Its time, in units of the file's clock.
    time: u64,
    /// Whether it is the cluster's first block.
    first: bool,
    /// The other tracks' blocks before it in the cluster, of its time or later.
    beside: Vec<Element>,
}

/// A segment of unknown size's size field.
const UNKNOWN_SIZE_BYTES: [u8; 8] = [0x01, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF];

/// An element's id as it is written.
fn id_bytes(id: u32) -> Vec<u8> {
    let bytes = id.to_be_bytes();
    let skip = bytes.iter().take_while(|byte| **byte == 0).count();
    bytes[skip..].to_vec()
}

fn read_up_to<R: Read>(file: &mut R, buffer: &mut [u8]) -> io::Result<usize> {
    let mut got = 0;
    while got < buffer.len() {
        match file.read(&mut buffer[got..])? {
            0 => break,
            read => got += read,
        }
    }
    Ok(got)
}

/// One element's header: its id, where its data begins and how long it is.
#[derive(Debug, Clone, Copy)]
struct Element {
    id: u32,
    start: u64,
    data: u64,
    size: u64,
}

impl Element {
    fn end(&self) -> u64 {
        self.data.saturating_add(self.size)
    }
}

#[derive(Debug, Clone, Copy)]
struct CuePoint {
    time: u64,
    track: u64,
    /// Relative to the segment's data.
    cluster: u64,
}

struct Walk<'a, R> {
    file: &'a mut R,
    length: u64,
}

impl<R: Read + Seek> Walk<'_, R> {
    /// Reads a variable-length number at the reader's place: an id keeps its marker, a size loses it.
    fn vint(&mut self, keep_marker: bool) -> Result<(u64, u64), SliceError> {
        let mut first = [0u8; 1];
        self.file.read_exact(&mut first)?;
        let length = first[0].leading_zeros() as u64 + 1;
        if length > 8 || (keep_marker && length > 4) {
            return Err(SliceError::NotMatroska(
                "a number longer than it can be".into(),
            ));
        }
        let mask = 0xFFu8.checked_shr(length as u32).unwrap_or(0);
        let mut value = u64::from(if keep_marker {
            first[0]
        } else {
            first[0] & mask
        });
        let mut all_ones = value == u64::from(mask);
        for _ in 1..length {
            let mut next = [0u8; 1];
            self.file.read_exact(&mut next)?;
            all_ones &= next[0] == 0xFF;
            value = (value << 8) | u64::from(next[0]);
        }
        if !keep_marker && all_ones {
            return Ok((UNKNOWN_SIZE, length));
        }
        Ok((value, length))
    }

    fn element(&mut self, at: u64) -> Result<Element, SliceError> {
        if at >= self.length {
            return Err(SliceError::NotMatroska(
                "an element past the end of the file".into(),
            ));
        }
        self.file.seek(SeekFrom::Start(at))?;
        let (id, id_length) = self.vint(true)?;
        let (size, size_length) = self.vint(false)?;
        Ok(Element {
            id: id as u32,
            start: at,
            data: at + id_length + size_length,
            size,
        })
    }

    fn bytes(&mut self, from: u64, to: u64) -> Result<Vec<u8>, SliceError> {
        if to < from || to - from > KEPT_BYTES || to > self.length {
            return Err(SliceError::NotMatroska(
                "an element too long to keep".into(),
            ));
        }
        self.file.seek(SeekFrom::Start(from))?;
        let mut bytes = alloc::vec![0u8; (to - from) as usize];
        self.file.read_exact(&mut bytes)?;
        Ok(bytes)
    }

    fn unsigned(&mut self, element: &Element) -> Result<u64, SliceError> {
        if element.size > 8 {
            return Err(SliceError::NotMatroska(
                "a number of more than eight bytes".into(),
            ));
        }
        let bytes = self.bytes(element.data, element.end())?;
        Ok(bytes
            .iter()
            .fold(0, |value, byte| (value << 8) | u64::from(*byte)))
    }

    /// The children of `parent`, in order.
    fn children(&mut self, parent: &Element) -> Result<Vec<Element>, SliceError> {
        if parent.size == UNKNOWN_SIZE || parent.size > KEPT_BYTES {
            return Err(SliceError::NotMatroska("a list without a size".into()));
        }
        let mut found = Vec::new();
        let mut at = parent.data;
        while at < parent.end() {
            let child = self.element(at)?;
            if child.size == UNKNOWN_SIZE {
                break;
            }
            at = child.end();
            found.push(child);
        }
        Ok(found)
    }

    /// Where a seek head says the cues are, relative to the segment's data.
    fn cues_position(&mut self, head: &Element) -> Result<Option<u64>, SliceError> {
        for seek in self.children(head)? {
            if seek.id != SEEK {
                continue;
            }
            let (mut id, mut position) = (None, None);
            for field in self.children(&seek)? {
                match field.id {
                    SEEK_ID => id = Some(self.bytes(field.data, field.end())?),
                    SEEK_POSITION => position = Some(self.unsigned(&field)?),
                    _ => {}
                }
            }
            if id.as_deref() == Some(id_bytes(CUES).as_slice()) {
                return Ok(position);
            }
        }
        Ok(None)
    }

    /// The cues, read from the file once: there are thousands, of a few bytes each.
    fn cues(&mut self, cues: &Element) -> Result<Vec<CuePoint>, SliceError> {
        let bytes = self.bytes(cues.start, cues.end())?;
        let length = bytes.len() as u64;
        let mut kept = Walk {
            file: &mut Cursor::new(bytes),
            length,
        };
        let cues = kept.element(0)?;
        kept.cue_points(&cues)
    }

    fn cue_points(&mut self, cues: &Element) -> Result<Vec<CuePoint>, SliceError> {
        let mut points = Vec::new();
        for point in self.children(cues)? {
            if point.id != CUE_POINT {
                continue;
            }
            let mut time = None;
            let mut positions = Vec::new();
            for field in self.children(&point)? {
                match field.id {
                    CUE_TIME => time = Some(self.unsigned(&field)?),
                    CUE_TRACK_POSITIONS => positions.push(field),
                    _ => {}
                }
            }
            let Some(time) = time else { continue };
            for position in positions {
                let (mut track, mut cluster) = (None, None);
                for field in self.children(&position)? {
                    match field.id {
                        CUE_TRACK => track = Some(self.unsigned(&field)?),
                        CUE_CLUSTER_POSITION => cluster = Some(self.unsigned(&field)?),
                        _ => {}
                    }
                }
                if let (Some(track), Some(cluster)) = (track, cluster) {
                    points.push(CuePoint {
                        time,
                        track,
                        cluster,
                    });
                }
            }
        }
        points.sort_by_key(|point| point.time);
        Ok(points)
    }

    /// A cluster's time, from its `Timestamp`, which comes before its blocks.
    fn cluster_time(&mut self, cluster: &Element) -> Result<Option<u64>, SliceError> {
        let mut at = cluster.data;
        for _ in 0..8 {
            let child = self.element(at)?;
            match child.id {
                TIMESTAMP => return self.unsigned(&child).map(Some),
                SIMPLE_BLOCK | BLOCK_GROUP => return Ok(None),
                _ if child.size == UNKNOWN_SIZE => return Ok(None),
                _ => at = child.end(),
            }
        }
        Ok(None)
    }

    /// Where the first cluster after `chosen` begins whose time is `past`, walked to from the cluster at `from`; `end`
    /// when there is none, or none within [`WALKED`] elements.
    fn cluster_past(
        &mut self,
        from: u64,
        chosen: u64,
        end: u64,
        past: impl Fn(u64) -> bool,
    ) -> Result<u64, SliceError> {
        let mut at = from;
        for _ in 0..WALKED {
            if at >= end {
                break;
            }
            let element = self.element(at)?;
            if element.id == CLUSTER
                && at > chosen
                && self.cluster_time(&element)?.is_some_and(&past)
            {
                return Ok(at);
            }
            at = match element.size {
                UNKNOWN_SIZE => match self.cluster_after(element.data, end)? {
                    Some((next, _)) => next.start,
                    None => break,
                },
                _ => element.end(),
            };
        }
        Ok(end)
    }

    /// The block of `element` (a simple block, or a group's): its track, its time after its cluster's, and whether a
    /// decoder can begin at it. `None` for a group without one.
    fn block(&mut self, element: &Element) -> Result<Option<(u64, i16, bool)>, SliceError> {
        let (at, whole) = match element.id {
            SIMPLE_BLOCK => (element.data, None),
            _ => {
                let fields = self.children(element)?;
                let Some(block) = fields.iter().find(|field| field.id == BLOCK) else {
                    return Ok(None);
                };
                let whole = !fields.iter().any(|field| field.id == REFERENCE_BLOCK);
                (block.data, Some(whole))
            }
        };
        self.file.seek(SeekFrom::Start(at))?;
        let (track, _) = self.vint(false)?;
        let mut rest = [0u8; 3];
        self.file.read_exact(&mut rest)?;
        let after = i16::from_be_bytes([rest[0], rest[1]]);
        Ok(Some((track, after, whole.unwrap_or(rest[2] & 0x80 != 0))))
    }

    /// The picture of `track` at `time` a decoder can begin at, in `cluster`, whose own time is `cluster_time`; `None`
    /// when the cluster has none there.
    fn named(
        &mut self,
        cluster: &Element,
        cluster_time: u64,
        track: u64,
        time: u64,
    ) -> Result<Option<Named>, SliceError> {
        let end = match cluster.size {
            UNKNOWN_SIZE => self.length,
            _ => cluster.end().min(self.length),
        };
        let mut beside = Vec::new();
        let mut first = true;
        let mut at = cluster.data;
        for _ in 0..CLUSTER_ELEMENTS {
            if at >= end {
                break;
            }
            let element = self.element(at)?;
            // A cluster of unknown size ends where something that is none of its own comes.
            if element.size == UNKNOWN_SIZE || matches!(element.id, CLUSTER | CUES) {
                break;
            }
            at = element.end();
            if !matches!(element.id, SIMPLE_BLOCK | BLOCK_GROUP) {
                continue;
            }
            let Some((of, after, key)) = self.block(&element)? else {
                continue;
            };
            let here = cluster_time.saturating_add_signed(i64::from(after));
            if of == track && here == time && key {
                return Ok(Some(Named {
                    block: element,
                    time,
                    first,
                    beside,
                }));
            }
            first = false;
            if of != track && here >= time {
                beside.push(element);
            }
        }
        Ok(None)
    }

    /// The time of the first block of `track` in `cluster`, whose own is `cluster_time`.
    fn first_of(
        &mut self,
        cluster: &Element,
        cluster_time: u64,
        track: u64,
    ) -> Result<Option<u64>, SliceError> {
        let end = match cluster.size {
            UNKNOWN_SIZE => self.length,
            _ => cluster.end().min(self.length),
        };
        let mut at = cluster.data;
        for _ in 0..CLUSTER_ELEMENTS {
            if at >= end {
                break;
            }
            let element = self.element(at)?;
            if element.size == UNKNOWN_SIZE || matches!(element.id, CLUSTER | CUES) {
                break;
            }
            at = element.end();
            if !matches!(element.id, SIMPLE_BLOCK | BLOCK_GROUP) {
                continue;
            }
            if let Some((of, after, _)) = self.block(&element)?
                && of == track
            {
                return Ok(Some(cluster_time.saturating_add_signed(i64::from(after))));
            }
        }
        Ok(None)
    }

    /// The beginning of a cluster of time `cluster_time` that begins with `named` and what is beside it: the rest of
    /// `cluster` follows it.
    fn cluster_from(
        &mut self,
        cluster: &Element,
        cluster_time: u64,
        named: &Named,
    ) -> Result<Vec<u8>, SliceError> {
        let mut body = id_bytes(TIMESTAMP);
        body.push(0x88);
        body.extend(cluster_time.to_be_bytes());
        for block in core::iter::once(&named.block).chain(&named.beside) {
            body.extend(self.bytes(block.start, block.end())?);
            if body.len() as u64 > KEPT_BYTES {
                return Err(SliceError::NotMatroska(
                    "more before a picture than is kept".into(),
                ));
            }
        }
        let mut bytes = id_bytes(CLUSTER);
        match cluster.size {
            UNKNOWN_SIZE => bytes.extend(UNKNOWN_SIZE_BYTES),
            _ => {
                let size = body.len() as u64 + cluster.end().saturating_sub(named.block.end());
                bytes.extend((size | 1 << 56).to_be_bytes());
            }
        }
        bytes.extend(body);
        Ok(bytes)
    }

    /// Whether the first block of `track` in a cluster is one a decoder can begin at; `None` when it cannot be told
    /// within the cluster's first elements.
    fn begins_with_key(
        &mut self,
        cluster: &Element,
        track: u64,
    ) -> Result<Option<bool>, SliceError> {
        let mut at = cluster.data;
        for _ in 0..64 {
            if cluster.size != UNKNOWN_SIZE && at >= cluster.end() {
                return Ok(None);
            }
            let child = self.element(at)?;
            match child.id {
                SIMPLE_BLOCK | BLOCK_GROUP => {
                    if let Some((_, _, key)) = self
                        .block(&child)?
                        .filter(|(number, _, _)| *number == track)
                    {
                        return Ok(Some(key));
                    }
                }
                CLUSTER => return Ok(None),
                _ => {}
            }
            if child.size == UNKNOWN_SIZE {
                return Ok(None);
            }
            at = child.end();
        }
        Ok(None)
    }

    /// The first cluster at or after `from`, within [`LOOK_BYTES`], with its time: one whose id is followed by a
    /// size and a `Timestamp` that read.
    fn cluster_after(&mut self, from: u64, end: u64) -> Result<Option<(Element, u64)>, SliceError> {
        let stop = from.saturating_add(LOOK_BYTES).min(end);
        let marker = id_bytes(CLUSTER);
        let mut at = from;
        let mut window = alloc::vec![0u8; 64 * 1024];
        while at < stop {
            self.file.seek(SeekFrom::Start(at))?;
            let got = read_up_to(self.file, &mut window)?;
            if got < marker.len() {
                return Ok(None);
            }
            let found = window[..got]
                .windows(marker.len())
                .position(|bytes| bytes == marker.as_slice());
            match found {
                Some(offset) => {
                    let candidate = at + offset as u64;
                    if let Ok(cluster) = self.element(candidate)
                        && cluster.id == CLUSTER
                        && let Ok(Some(time)) = self.cluster_time(&cluster)
                    {
                        return Ok(Some((cluster, time)));
                    }
                    at = candidate + 1;
                }
                None => at += (got - (marker.len() - 1)) as u64,
            }
        }
        Ok(None)
    }

    /// The cluster to begin at for `target` in a segment without cues: found from an estimate, then walked forward.
    fn search(
        &mut self,
        first: u64,
        end: u64,
        target: u64,
        duration: Option<u64>,
        picture: Option<u64>,
    ) -> Result<u64, SliceError> {
        let first_element = self.element(first)?;
        let first_time = self.cluster_time(&first_element)?.unwrap_or(0);
        if target <= first_time {
            return Ok(first);
        }
        // The last cluster known to begin at or before the target, and a place known to be past it.
        let (mut low, mut high) = (first, end);
        let mut guess = match duration.filter(|units| *units > 0) {
            Some(units) => {
                first
                    + ((end - first) as u128 * u128::from(target.min(units)) / u128::from(units))
                        as u64
            }
            None => first + (end - first) / 2,
        };
        for _ in 0..GUESSES {
            if high - low <= LOOK_BYTES {
                break;
            }
            match self.cluster_after(guess, high)? {
                Some((cluster, time)) if time <= target => low = cluster.start,
                _ => high = guess,
            }
            guess = low + (high - low) / 2;
        }
        // Forward, cluster by cluster, to the last at or before the target; of those the last a decoder can begin
        // with.
        let mut chosen = low;
        let mut keyed = None;
        let mut at = low;
        for _ in 0..WALKED {
            let cluster = match self.element(at) {
                Ok(cluster) if cluster.id == CLUSTER => cluster,
                _ => match self.cluster_after(at, end)? {
                    Some((cluster, _)) => cluster,
                    None => break,
                },
            };
            let start = cluster.start;
            let Some(time) = self.cluster_time(&cluster)? else {
                break;
            };
            if time > target {
                break;
            }
            chosen = start;
            if let Some(track) = picture
                && self.begins_with_key(&cluster, track)? == Some(true)
            {
                keyed = Some(start);
            }
            if cluster.size == UNKNOWN_SIZE {
                match self.cluster_after(cluster.data, end)? {
                    Some((next, _)) => at = next.start,
                    None => break,
                }
            } else {
                at = cluster.end();
            }
            if at >= end {
                break;
            }
        }
        Ok(keyed.unwrap_or(chosen))
    }
}
