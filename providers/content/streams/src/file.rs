//! The lent file's index, read once for the same bytes.

use std::io::{self, Read, Seek, SeekFrom};
use std::time::{SystemTime, UNIX_EPOCH};

use areyto_api::ByteStream;
use areyto_api::error;
use areyto_api::guatiao::Status;
use areyto_api::guatiao::library::{Object, ProviderError};
use areyto_api::kinds::output::Lent;
use cibucan_kit::slice::{self, Places, SliceError};

use crate::ways::{Facts, Own};
use crate::{avi, matroska, program};

/// Owns the loan while a slice of it is being read by a making.
pub(crate) struct File {
    stream: Object<dyn ByteStream>,
    at: u64,
}

impl File {
    pub(crate) fn open(lent: &mut dyn Lent) -> Result<Self, ProviderError> {
        Ok(Self {
            stream: lent.open(0)?,
            at: 0,
        })
    }

    pub(crate) fn size(&mut self) -> Result<u64, ProviderError> {
        u64::try_from(ByteStream::size(&mut *self.stream)?)
            .map_err(|_| error::unsupported("the source does not say how large it is"))
    }
}

impl Read for File {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        let mut reader = areyto_kit::Reader::at(&mut *self.stream, self.at);
        let read = reader.read(bytes)?;
        self.at = reader.position();
        Ok(read)
    }
}

impl Seek for File {
    fn seek(&mut self, position: SeekFrom) -> io::Result<u64> {
        let mut reader = areyto_kit::Reader::at(&mut *self.stream, self.at);
        self.at = reader.seek(position)?;
        Ok(self.at)
    }
}

/// What the slicer is given of a Matroska file it refuses as it is.
const PLAYED: matroska::Wanted = matroska::Wanted {
    chapters: false,
    cues: true,
    clusters: true,
};

/// The lent file as the slicer reads it.
pub(crate) enum Sliceable {
    AsItIs(File),
    /// What stands whole in a Matroska file that is cut short or damaged.
    Parts(matroska::View<File>),
}

impl Sliceable {
    pub(crate) fn of(file: File, own: &Own) -> Result<Self, ProviderError> {
        Ok(match own {
            Own::Parts => Self::Parts(matroska::view(file, PLAYED)?),
            _ => Self::AsItIs(file),
        })
    }
}

impl Read for Sliceable {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        match self {
            Self::AsItIs(file) => file.read(bytes),
            Self::Parts(parts) => parts.read(bytes),
        }
    }
}

impl Seek for Sliceable {
    fn seek(&mut self, position: SeekFrom) -> io::Result<u64> {
        match self {
            Self::AsItIs(file) => file.seek(position),
            Self::Parts(parts) => parts.seek(position),
        }
    }
}

// One kept as "stream-index-1" may call a Matroska file an MP4, so none of that name is read.
const INDEX: &str = "stream-index-2";
const MATROSKA: &str = "video/x-matroska";
const MP4: &str = "video/mp4";
/// A container the engine is left to see for itself.
const PROBED: &str = "video/*";
/// Kept in place of an index, for a file that has none to read.
const CANNOT: u8 = 2;
const DAY_S: u64 = 86_400;

fn unix_s() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn negative_is_fresh(bytes: &[u8], now: u64) -> bool {
    match bytes.split_first() {
        Some((&CANNOT, time)) => <[u8; 8]>::try_from(time).is_ok_and(|time| {
            now.checked_sub(u64::from_le_bytes(time))
                .is_some_and(|age| age < DAY_S)
        }),
        _ => false,
    }
}

fn cannot() -> ProviderError {
    error::unsupported(
        "its file cannot be begun part of the way through, so nothing is converted from it",
    )
}

/// What is kept of a program stream and of an AVI, after their kind.
const PROGRAM: u8 = 3;
const AVI: u8 = 4;
/// The index of a Matroska file read from its parts.
const PARTS: u8 = 5;

/// A sound track of a program stream as one number: its stream id, and its sub-stream id when it has one.
fn sound_number((id, sub): (u8, Option<u8>)) -> u64 {
    u64::from(id) << 16 | sub.map_or(0, |sub| 0x100 | u64::from(sub))
}

fn sound_of(number: u64) -> Option<(u8, Option<u8>)> {
    let sub = (number & 0x100 != 0).then_some((number & 0xff) as u8);
    Some((u8::try_from(number >> 16).ok()?, sub))
}

fn encode(kind: u8, numbers: impl IntoIterator<Item = u64>) -> Vec<u8> {
    let mut bytes = vec![kind];
    for n in numbers {
        bytes.extend_from_slice(&n.to_le_bytes());
    }
    bytes
}

fn program_index(size: u64, timing: &program::Timing) -> Vec<u8> {
    let first = [
        size,
        timing.origin,
        u64::from(timing.picture.unwrap_or(0)),
        u64::from(timing.h264),
    ];
    let sounds = timing.sounds.iter().copied().map(sound_number);
    encode(PROGRAM, first.into_iter().chain(sounds))
}

/// A file the engine looks into itself, begun by this library's own reader.
fn probed(size: u64, own: Own) -> Facts {
    Facts {
        container: PROBED,
        size,
        places: Places::default(),
        own,
    }
}

fn decode(bytes: &[u8]) -> Option<Facts> {
    let (&kind, numbers) = bytes.split_first()?;
    let (values, rest) = numbers.as_chunks::<8>();
    if !rest.is_empty() {
        return None;
    }
    let mut numbers = values.iter().map(|n| u64::from_le_bytes(*n));
    let size = numbers.next()?;
    let container = match kind {
        0 | PARTS => MATROSKA,
        1 => MP4,
        PROGRAM => {
            let timing = program::Timing {
                origin: numbers.next()?,
                picture: u8::try_from(numbers.next()?).ok().filter(|id| *id > 0),
                h264: numbers.next()? != 0,
                sounds: numbers.map(sound_of).collect::<Option<_>>()?,
            };
            return Some(probed(size, Own::Program(timing)));
        }
        AVI => return Some(probed(size, Own::Avi)),
        _ => return None,
    };
    let duration_ms = match numbers.next()? {
        0 => None,
        n => Some(n),
    };
    let begins_ms: Vec<_> = numbers.collect();
    if begins_ms.windows(2).any(|times| times[0] >= times[1]) {
        return None;
    }
    Some(Facts {
        container,
        size,
        places: Places {
            begins_ms,
            duration_ms,
        },
        own: match kind {
            PARTS => Own::Parts,
            _ => Own::Sliced,
        },
    })
}

/// Keeps that the file has no way in, and says so.
fn refused(lent: &mut dyn Lent) -> ProviderError {
    let mut mark = [CANNOT; 9];
    mark[1..].copy_from_slice(&unix_s().to_le_bytes());
    let _ = lent.remember(INDEX, &mark);
    cannot()
}

pub(crate) fn facts(lent: &mut dyn Lent) -> Result<Facts, ProviderError> {
    if let Some(kept) = lent.recall(INDEX)? {
        if negative_is_fresh(kept.as_ref(), unix_s()) {
            return Err(cannot());
        }
        if let Some(facts) = decode(kept.as_ref()) {
            return Ok(facts);
        }
    }
    let mut file = File::open(lent)?;
    let size = file.size()?;
    let failed = |why: io::Error| error::internal(&format!("its file could not be read: {why}"));
    let mut head = Vec::new();
    Read::by_ref(&mut file)
        .take(12)
        .read_to_end(&mut head)
        .map_err(failed)?;
    if head.len() < 4 {
        return Err(failed(io::ErrorKind::UnexpectedEof.into()));
    }
    file.rewind().map_err(failed)?;
    if program::sniff(&head) {
        let found = program::head(&mut file).map_err(failed)?;
        if found.streams.is_empty() {
            return Err(refused(lent));
        }
        let timing = found.timing();
        let _ = lent.remember(INDEX, &program_index(size, &timing));
        return Ok(probed(size, Own::Program(timing)));
    }
    if head.starts_with(b"RIFF") && head.get(8..12) == Some(b"AVI ") {
        let header = match avi::header(&mut file) {
            Ok(header) => header,
            Err(why) if why.status == Status::GUATIAO_ERR_BAD_VALUE => return Err(refused(lent)),
            Err(why) => return Err(why),
        };
        if !avi::indexed(&mut file, &header).map_err(failed)? {
            return Err(refused(lent));
        }
        let _ = lent.remember(INDEX, &encode(AVI, [size]));
        return Ok(probed(size, Own::Avi));
    }
    // An EBML header; whatever else a slice is made of is an MP4.
    let is_matroska = head.starts_with(&[0x1a, 0x45, 0xdf, 0xa3]);
    let container = if is_matroska { MATROSKA } else { MP4 };
    // The slicer reads no file that is cut short, so a Matroska one is given to it by its parts.
    let cut = is_matroska && matroska::short(&mut file).map_err(failed)?.is_some();
    let as_it_is = match cut {
        true => None,
        false => match slice::places(&mut file) {
            Ok(places) => Some(places),
            // A source that cannot be read now may be in a moment.
            Err(SliceError::Io(why)) => return Err(failed(why)),
            Err(_) => None,
        },
    };
    let (places, own) = match as_it_is {
        Some(places) => (places, Own::Sliced),
        None if !is_matroska => return Err(refused(lent)),
        None => {
            let parts = match matroska::view(file, PLAYED) {
                Ok(parts) => parts,
                Err(why) if why.status == Status::GUATIAO_ERR_BAD_VALUE => {
                    return Err(refused(lent));
                }
                Err(why) => return Err(why),
            };
            match slice::places(parts) {
                Ok(places) => (places, Own::Parts),
                Err(SliceError::Io(why)) => return Err(failed(why)),
                Err(_) => return Err(refused(lent)),
            }
        }
    };
    let kind = match own {
        Own::Parts => PARTS,
        _ => u8::from(!is_matroska),
    };
    let mut bytes = vec![kind];
    for n in [size, places.duration_ms.unwrap_or_default()]
        .iter()
        .chain(&places.begins_ms)
    {
        bytes.extend_from_slice(&n.to_le_bytes());
    }
    // A node may forget the index or decline to keep a large one.
    let _ = lent.remember(INDEX, &bytes);
    Ok(Facts {
        container,
        places,
        size,
        own,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_negative_index_last_seen_a_day_ago_is_forgotten() {
        let mut kept = [CANNOT; 9];
        kept[1..].copy_from_slice(&123_u64.to_le_bytes());
        assert!(negative_is_fresh(&kept, 123 + DAY_S - 1));
        assert!(!negative_is_fresh(&kept, 123 + DAY_S));
        assert!(!negative_is_fresh(&[CANNOT], 123));
    }

    #[test]
    fn a_saved_index_must_read_in_order_and_have_every_field() {
        let index = |values: &[u64]| {
            let mut bytes = vec![0];
            bytes.extend(values.iter().flat_map(|n| n.to_le_bytes()));
            bytes
        };
        let facts = decode(&index(&[5_000, 10_000, 0, 4_000])).expect("a complete index");
        assert_eq!(facts.size, 5_000);
        assert_eq!(facts.places.duration_ms, Some(10_000));
        assert_eq!(facts.places.begins_ms, [0, 4_000]);
        assert!(decode(&index(&[5_000, 10_000, 4_000, 0])).is_none());
        assert!(decode(&index(&[5_000])).is_none());
        assert!(decode(&[0, 1, 2]).is_none());
    }

    #[test]
    fn what_is_kept_of_a_program_stream_and_an_avi_reads_back() {
        let timing = program::Timing {
            origin: 48_600,
            picture: Some(0xe0),
            h264: false,
            sounds: vec![(0xbd, Some(0x80)), (0xc0, None), (0xbd, Some(0))],
        };
        let facts = decode(&program_index(7_000, &timing)).expect("a program stream");
        assert_eq!((facts.container, facts.size), (PROBED, 7_000));
        assert_eq!(facts.own, Own::Program(timing));
        let facts = decode(&encode(AVI, [9])).expect("an AVI");
        assert_eq!((facts.own, facts.size), (Own::Avi, 9));
        assert!(decode(&encode(PROGRAM, [1, 2])).is_none());
    }
}
