//! The frames the target writes to the helper's standard input, one after another: each its time
//! in nanoseconds since the Unix epoch (`u64`, little-endian), its length (`u32`, little-endian),
//! then its bytes. The stream ends where the input ends, between two frames.

use std::io::{self, Read, Write};

/// The largest frame either side accepts: the capture walk's buffer.
pub const MAX_FRAME: usize = areyto_kit::capture::BUFFER;

/// A capture's time as nanoseconds since the Unix epoch; a time before it is 0.
pub fn nanos(seconds: i64, nanos: u32) -> u64 {
    u64::try_from(seconds).map_or(0, |s| {
        s.saturating_mul(1_000_000_000)
            .saturating_add(u64::from(nanos))
    })
}

/// Writes one frame.
///
/// # Errors
///
/// `InvalidInput` for a frame past [`MAX_FRAME`]; when `out` fails.
pub fn write(out: &mut impl Write, at: u64, data: &[u8]) -> io::Result<()> {
    let len = u32::try_from(data.len())
        .ok()
        .filter(|_| data.len() <= MAX_FRAME)
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("a frame of {} bytes, past {MAX_FRAME}", data.len()),
            )
        })?;
    out.write_all(&at.to_le_bytes())?;
    out.write_all(&len.to_le_bytes())?;
    out.write_all(data)
}

/// Reads one frame into `data`, answering its time, or `None` at the end of the stream.
///
/// # Errors
///
/// `UnexpectedEof` when the stream ends inside a frame; `InvalidData` for a length past
/// [`MAX_FRAME`], before anything is allocated for it; when `input` fails.
pub fn read(input: &mut impl Read, data: &mut Vec<u8>) -> io::Result<Option<u64>> {
    let mut head = [0_u8; 12];
    let mut got = 0;
    while got < head.len() {
        match input.read(&mut head[got..]) {
            Ok(0) if got == 0 => return Ok(None),
            Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
            Ok(n) => got += n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    let (at, len) = head.split_at(8);
    let at = u64::from_le_bytes(at.try_into().map_err(io::Error::other)?);
    let len = u32::from_le_bytes(len.try_into().map_err(io::Error::other)?);
    let len = usize::try_from(len)
        .ok()
        .filter(|len| *len <= MAX_FRAME)
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("a frame of {len} bytes, past {MAX_FRAME}"),
            )
        })?;
    data.resize(len, 0);
    input.read_exact(data)?;
    Ok(Some(at))
}
