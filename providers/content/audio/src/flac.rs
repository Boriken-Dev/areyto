//! A FLAC file's metadata blocks, for what the tag reader leaves out: the sample rate, and the cue
//! sheet as a `CUESHEET` comment (text, with titles) or a `CUESHEET` block (binary, times only).

use std::io::{ErrorKind, Read, Seek, SeekFrom};

use areyto_api::guatiao::library::ProviderError;
use areyto_kit::cue::{self, Track};
use areyto_kit::from_io;

const STREAMINFO: u8 = 0;
const VORBIS_COMMENT: u8 = 4;
const CUESHEET: u8 = 5;
/// How many blocks are read before giving up: a real file has a handful.
const MAX_BLOCKS: usize = 1024;

/// What the blocks say.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Meta {
    /// Samples a second, from `STREAMINFO`.
    pub sample_rate: Option<u32>,
    /// The text of a `CUESHEET` comment.
    pub cue_text: Option<String>,
    /// The tracks of a `CUESHEET` block, untitled.
    pub cue_block: Vec<Track>,
}

impl Meta {
    /// Whether it holds a cue sheet of either kind.
    pub fn has_cue(&self) -> bool {
        self.cue_text.is_some() || !self.cue_block.is_empty()
    }

    /// The sheet's tracks: the comment's when it reads, else the block's.
    pub fn tracks(&self) -> Vec<Track> {
        self.cue_text
            .as_deref()
            .and_then(|text| cue::parse(text).ok())
            .and_then(|sheet| {
                let file = sheet.files.into_iter().find(|f| !f.tracks.is_empty())?;
                Some(file.tracks)
            })
            .unwrap_or_else(|| self.cue_block.clone())
    }
}

fn u32_le(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

fn u64_be(bytes: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_be_bytes(bytes.get(at..at + 8)?.try_into().ok()?))
}

/// The value of the first `CUESHEET=` comment.
fn cue_comment(body: &[u8]) -> Option<String> {
    let vendor = usize::try_from(u32_le(body, 0)?).ok()?;
    let mut at = 4usize.checked_add(vendor)?;
    let count = u32_le(body, at)?;
    at += 4;
    for _ in 0..count {
        let length = usize::try_from(u32_le(body, at)?).ok()?;
        at += 4;
        let comment = body.get(at..at.checked_add(length)?)?;
        at += length;
        let Some(split) = comment.iter().position(|b| *b == b'=') else {
            continue;
        };
        if comment[..split].eq_ignore_ascii_case(b"CUESHEET") {
            return Some(String::from_utf8_lossy(&comment[split + 1..]).into_owned());
        }
    }
    None
}

/// The tracks of a `CUESHEET` block, each starting at its index 1, in milliseconds at
/// `sample_rate`. The lead-out track has no index points, so it gives no track.
fn cue_block(body: &[u8], sample_rate: u32) -> Vec<Track> {
    // Catalog number (128), lead-in samples (8), flags (1), reserved (258).
    const TRACKS: usize = 128 + 8 + 1 + 258;
    let mut tracks = Vec::new();
    let Some(&count) = body.get(TRACKS) else {
        return tracks;
    };
    let mut at = TRACKS + 1;
    for _ in 0..count {
        let (Some(offset), Some(&number)) = (u64_be(body, at), body.get(at + 8)) else {
            break;
        };
        // Offset (8), number (1), ISRC (12), flags (1), reserved (13).
        let Some(&indexes) = body.get(at + 35) else {
            break;
        };
        at += 36;
        let mut start = None;
        for _ in 0..indexes {
            let (Some(index_offset), Some(&index)) = (u64_be(body, at), body.get(at + 8)) else {
                return tracks;
            };
            at += 12;
            if index == 1 {
                start = offset.checked_add(index_offset);
            }
        }
        let ms = start.and_then(|s| (u128::from(s) * 1000).checked_div(u128::from(sample_rate)));
        if let Some(ms) = ms {
            tracks.push(Track {
                number: u32::from(number),
                start_ms: u64::try_from(ms).unwrap_or(u64::MAX),
                ..Track::default()
            });
        }
    }
    tracks
}

/// Reads the metadata blocks of the FLAC `reader` is at the start of. A file that ends inside its
/// blocks (a head of it) answers what came before.
///
/// # Errors
///
/// `bad_value` when it does not start `fLaC`; a read that fails for another reason than its end.
pub fn read<R: Read + Seek>(reader: &mut R) -> Result<Meta, ProviderError> {
    let mut meta = Meta::default();
    let mut magic = [0; 4];
    reader.read_exact(&mut magic).map_err(|e| from_io(&e))?;
    if &magic != b"fLaC" {
        return Err(areyto_api::error::bad_value("not a FLAC file"));
    }
    let mut block = None;
    for _ in 0..MAX_BLOCKS {
        let mut header = [0; 4];
        match reader.read_exact(&mut header) {
            Ok(()) => {}
            Err(e) if e.kind() == ErrorKind::UnexpectedEof => break,
            Err(e) => return Err(from_io(&e)),
        }
        let kind = header[0] & 0x7f;
        let length = u32::from_be_bytes([0, header[1], header[2], header[3]]);
        if [STREAMINFO, VORBIS_COMMENT, CUESHEET].contains(&kind) {
            let mut body = vec![0; usize::try_from(length).unwrap_or(0)];
            match reader.read_exact(&mut body) {
                Ok(()) => {}
                Err(e) if e.kind() == ErrorKind::UnexpectedEof => break,
                Err(e) => return Err(from_io(&e)),
            }
            match kind {
                STREAMINFO => {
                    meta.sample_rate = body
                        .get(10..13)
                        .map(|b| {
                            (u32::from(b[0]) << 12)
                                | (u32::from(b[1]) << 4)
                                | (u32::from(b[2]) >> 4)
                        })
                        .filter(|rate| *rate > 0);
                }
                VORBIS_COMMENT => meta.cue_text = meta.cue_text.or_else(|| cue_comment(&body)),
                _ => block = Some(body),
            }
        } else {
            reader
                .seek(SeekFrom::Current(i64::from(length)))
                .map_err(|e| from_io(&e))?;
        }
        if header[0] & 0x80 != 0 {
            break;
        }
    }
    if let (Some(body), Some(rate)) = (block, meta.sample_rate) {
        meta.cue_block = cue_block(&body, rate);
    }
    Ok(meta)
}
