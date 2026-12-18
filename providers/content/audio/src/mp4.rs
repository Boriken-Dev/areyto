//! An MP4 audio file's chapters: the Nero chapter list (`moov/udta/chpl`) audiobooks carry.

use std::io::{ErrorKind, Read, Seek, SeekFrom};

use areyto_api::error;
use areyto_api::guatiao::library::ProviderError;
use areyto_kit::chapters::Chapter;
use areyto_kit::from_io;

/// The largest movie box read, in bytes.
pub const MAX_MOOV: u64 = 64 * 1024 * 1024;
/// How many top-level boxes are passed over looking for the movie box.
const MAX_BOXES: usize = 4096;

/// The boxes of `bytes`, as (kind, body).
fn boxes(mut bytes: &[u8]) -> impl Iterator<Item = ([u8; 4], &[u8])> {
    core::iter::from_fn(move || {
        let size = u32::from_be_bytes(bytes.get(..4)?.try_into().ok()?);
        let kind: [u8; 4] = bytes.get(4..8)?.try_into().ok()?;
        let (header, size) = match size {
            0 => (8, bytes.len()),
            1 => (
                16,
                usize::try_from(u64::from_be_bytes(bytes.get(8..16)?.try_into().ok()?)).ok()?,
            ),
            n => (8, usize::try_from(n).ok()?),
        };
        let body = bytes.get(header..size)?;
        bytes = &bytes[size..];
        Some((kind, body))
    })
}

fn child<'a>(bytes: &'a [u8], kind: &[u8; 4]) -> Option<&'a [u8]> {
    boxes(bytes).find(|(k, _)| k == kind).map(|(_, body)| body)
}

/// The chapters of a `chpl` box: start in 100 ns units, a title of at most 255 bytes.
fn chpl(body: &[u8]) -> Vec<Chapter> {
    let mut chapters = Vec::new();
    let Some(&version) = body.first() else {
        return chapters;
    };
    // Version and flags (4), and in version 1 four reserved bytes.
    let mut at = if version == 0 { 4 } else { 8 };
    let Some(&count) = body.get(at) else {
        return chapters;
    };
    at += 1;
    for _ in 0..count {
        let Some(start) = body
            .get(at..at + 8)
            .and_then(|b| b.try_into().ok())
            .map(u64::from_be_bytes)
        else {
            break;
        };
        let Some(&length) = body.get(at + 8) else {
            break;
        };
        at += 9;
        let Some(title) = body.get(at..at + usize::from(length)) else {
            break;
        };
        at += usize::from(length);
        chapters.push(Chapter {
            start_ms: start / 10_000,
            end_ms: None,
            title: String::from_utf8_lossy(title).into_owned(),
        });
    }
    chapters
}

/// The chapters of the MP4 file `reader` is at the start of; none when it has no chapter list.
///
/// # Errors
///
/// `refused` for a movie box over [`MAX_MOOV`]; a read that fails.
pub fn chapters<R: Read + Seek>(reader: &mut R) -> Result<Vec<Chapter>, ProviderError> {
    for _ in 0..MAX_BOXES {
        let mut header = [0; 8];
        match reader.read_exact(&mut header) {
            Ok(()) => {}
            Err(e) if e.kind() == ErrorKind::UnexpectedEof => return Ok(Vec::new()),
            Err(e) => return Err(from_io(&e)),
        }
        let mut size = u64::from(u32::from_be_bytes([
            header[0], header[1], header[2], header[3],
        ]));
        let mut taken = 8;
        if size == 1 {
            let mut large = [0; 8];
            reader.read_exact(&mut large).map_err(|e| from_io(&e))?;
            size = u64::from_be_bytes(large);
            taken = 16;
        }
        if size == 0 {
            // The last box runs to the end of the file.
            if &header[4..] != b"moov" {
                return Ok(Vec::new());
            }
            let mut body = Vec::new();
            reader
                .take(MAX_MOOV + 1)
                .read_to_end(&mut body)
                .map_err(|e| from_io(&e))?;
            return moov(&body);
        }
        let body = size
            .checked_sub(taken)
            .ok_or_else(|| error::bad_value("a box smaller than its header"))?;
        if &header[4..] == b"moov" {
            if body > MAX_MOOV {
                return Err(error::refused(&format!(
                    "a moov box of {body} bytes, over {MAX_MOOV}"
                )));
            }
            let mut bytes = vec![0; usize::try_from(body).unwrap_or(0)];
            reader.read_exact(&mut bytes).map_err(|e| from_io(&e))?;
            return moov(&bytes);
        }
        let step =
            i64::try_from(body).map_err(|_| error::bad_value("a box too large to pass over"))?;
        reader
            .seek(SeekFrom::Current(step))
            .map_err(|e| from_io(&e))?;
    }
    Ok(Vec::new())
}

fn moov(body: &[u8]) -> Result<Vec<Chapter>, ProviderError> {
    if u64::try_from(body.len()).unwrap_or(u64::MAX) > MAX_MOOV {
        return Err(error::refused("a moov box over its limit"));
    }
    Ok(child(body, b"udta")
        .and_then(|udta| child(udta, b"chpl"))
        .map(chpl)
        .unwrap_or_default())
}
