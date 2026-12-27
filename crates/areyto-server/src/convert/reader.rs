//! An item's bytes as a file a converter reads: `Read` and `Seek` over its source's own streams, which need be no disk.
//!
//! Reads are of a block at a time, larger as they go on one after another, so a source far away is asked few times;
//! what is held is read again without asking. A place elsewhere is sought in the stream, or opened anew where the
//! stream cannot seek.

use std::io::{self, Read, Seek, SeekFrom};

use areyto_api::ByteStream;
use areyto_api::error;
use areyto_api::guatiao::library::{Object, ProviderError};

/// The bytes asked for at first, and after a seek.
const LEAST: usize = 64 * 1024;
/// The most asked for at once.
const MOST: usize = 4 * 1024 * 1024;
/// How far ahead is read through rather than sought.
const NEAR: u64 = 256 * 1024;

/// Opens an item's bytes from an offset.
pub type Opener = Box<dyn Fn(u64) -> Result<Object<dyn ByteStream>, ProviderError> + Send>;

/// An item's bytes, read ahead.
pub struct Reader {
    open: Opener,
    /// The stream, and where in the item it is.
    stream: Option<(Object<dyn ByteStream>, u64)>,
    size: u64,
    at: u64,
    held: Vec<u8>,
    held_at: u64,
    ahead: usize,
}

impl core::fmt::Debug for Reader {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Reader")
            .field("size", &self.size)
            .field("at", &self.at)
            .finish_non_exhaustive()
    }
}

fn failed(why: &ProviderError) -> io::Error {
    io::Error::other(why.to_string())
}

impl Reader {
    /// The bytes `open` opens.
    ///
    /// # Errors
    ///
    /// When they cannot be opened, or their size is not known.
    pub fn new(open: Opener) -> io::Result<Reader> {
        let mut stream = open(0).map_err(|why| failed(&why))?;
        let size = ByteStream::size(&mut *stream).map_err(|why| failed(&why))?;
        let size = u64::try_from(size)
            .map_err(|_| io::Error::other("its source does not say how large it is"))?;
        Ok(Self::at(open, stream, size, 0))
    }

    fn at(open: Opener, stream: Object<dyn ByteStream>, size: u64, offset: u64) -> Self {
        Reader {
            open,
            stream: Some((stream, offset)),
            size,
            at: offset,
            held: Vec::new(),
            held_at: 0,
            ahead: LEAST,
        }
    }

    /// How large the item is.
    pub fn size(&self) -> u64 {
        self.size
    }

    /// A stream that stands at [`Reader::at`], reading through what lies between when it is near.
    fn stream(&mut self) -> io::Result<Object<dyn ByteStream>> {
        let at = self.at;
        if let Some((mut stream, mut here)) = self.stream.take() {
            if here < at && at - here <= NEAR {
                let mut skipped = vec![0; LEAST];
                while here < at {
                    let want = usize::try_from(at - here).unwrap_or(LEAST).min(LEAST);
                    match ByteStream::read(&mut *stream, &mut skipped[..want]) {
                        Ok(n) if n > 0 => here += n.unsigned_abs(),
                        _ => break,
                    }
                }
            }
            if here == at || ByteStream::seek(&mut *stream, at).is_ok_and(|now| now == at) {
                return Ok(stream);
            }
        }
        (self.open)(at).map_err(|why| failed(&why))
    }

    /// Holds a block from where it stands.
    fn fill(&mut self) -> io::Result<()> {
        let on = self.held_at + self.held.len() as u64 == self.at && !self.held.is_empty();
        self.ahead = match on {
            true => (self.ahead * 2).min(MOST),
            false => LEAST,
        };
        let mut stream = self.stream()?;
        let left = usize::try_from(self.size - self.at).unwrap_or(MOST);
        let want = self.ahead.min(left);
        self.held.resize(want, 0);
        self.held_at = self.at;
        let mut got = 0;
        while got < want {
            match ByteStream::read(&mut *stream, &mut self.held[got..]) {
                Ok(n) if n > 0 => got += usize::try_from(n).unwrap_or(0).min(want - got),
                Ok(_) => break,
                Err(why) if got == 0 => {
                    self.held.clear();
                    return Err(failed(&why));
                }
                // What came before the failure is read first; the rest is asked again when it is come to.
                Err(_) => {
                    self.held.truncate(got);
                    return Ok(());
                }
            }
        }
        self.held.truncate(got);
        if got == 0 {
            // Taken for its end, it would be a film that stops there with nobody told.
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                format!("its source ended at byte {} of {}", self.at, self.size),
            ));
        }
        self.stream = Some((stream, self.at + got as u64));
        Ok(())
    }
}

/// Gives a provider the same buffering and reopening as the reader, where the size is known.
pub(crate) fn buffered(open: Opener, offset: u64) -> Result<Object<dyn ByteStream>, ProviderError> {
    let mut stream = open(offset)?;
    let Ok(size) = ByteStream::size(&mut *stream)
        .and_then(|size| u64::try_from(size).map_err(|_| error::unsupported("size is unknown")))
    else {
        return Ok(stream);
    };
    Ok(Buffered(Reader::at(open, stream, size, offset)).into_object())
}

struct Buffered(Reader);

impl ByteStream for Buffered {
    fn read(&mut self, buffer: &mut [u8]) -> Result<i64, ProviderError> {
        self.0
            .read(buffer)
            .map(|n| n as i64)
            .map_err(|e| error::internal(&e.to_string()))
    }

    fn size(&mut self) -> Result<i64, ProviderError> {
        Ok(self.0.size as i64)
    }

    fn seek(&mut self, offset: u64) -> Result<u64, ProviderError> {
        self.0.at = offset;
        Ok(offset)
    }
}

impl Read for Reader {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if buffer.is_empty() || self.at >= self.size {
            return Ok(0);
        }
        let held = self.held_at..self.held_at + self.held.len() as u64;
        if !held.contains(&self.at) {
            self.fill()?;
        }
        let from = usize::try_from(self.at - self.held_at).unwrap_or(usize::MAX);
        let there = self.held.get(from..).unwrap_or_default();
        let count = there.len().min(buffer.len());
        buffer[..count].copy_from_slice(&there[..count]);
        self.at += count as u64;
        Ok(count)
    }
}

impl Seek for Reader {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let to = match to {
            SeekFrom::Start(at) => Some(at),
            SeekFrom::End(by) => self.size.checked_add_signed(by),
            SeekFrom::Current(by) => self.at.checked_add_signed(by),
        };
        self.at = to.ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidInput, "a place before its beginning")
        })?;
        Ok(self.at)
    }
}

#[cfg(test)]
mod tests {
    extern crate alloc;

    use alloc::sync::Arc;
    use std::sync::Mutex;

    use super::*;

    /// Bytes counted from 0 that note each time they are opened; `seeks` when they can be sought, and an end before
    /// their size when `ends` says so.
    struct Counted {
        at: u64,
        size: u64,
        ends: u64,
        seeks: bool,
    }

    impl ByteStream for Counted {
        fn read(&mut self, dst: &mut [u8]) -> Result<i64, ProviderError> {
            // Fewer than asked for, as a source far away gives.
            let count = dst.len().min(10_000).min((self.ends - self.at) as usize);
            for slot in &mut dst[..count] {
                *slot = (self.at % 251) as u8;
                self.at += 1;
            }
            Ok(count as i64)
        }

        fn size(&mut self) -> Result<i64, ProviderError> {
            Ok(self.size as i64)
        }

        fn seek(&mut self, offset: u64) -> Result<u64, ProviderError> {
            if !self.seeks {
                return Err(areyto_api::error::unsupported("no seeking here"));
            }
            self.at = offset;
            Ok(offset)
        }
    }

    fn reader(size: u64, ends: u64, seeks: bool) -> (Reader, Arc<Mutex<Vec<u64>>>) {
        let opened = Arc::new(Mutex::new(Vec::new()));
        let noted = Arc::clone(&opened);
        let open: Opener = Box::new(move |at| {
            noted.lock().expect("noted").push(at);
            Ok(Counted {
                at,
                size,
                ends,
                seeks,
            }
            .into_object())
        });
        (Reader::new(open).expect("opened"), opened)
    }

    #[test]
    fn every_byte_is_read_in_order_and_after_a_seek_either_way() {
        for seeks in [true, false] {
            let (mut reader, opened) = reader(1_000_000, 1_000_000, seeks);
            let mut all = Vec::new();
            reader.read_to_end(&mut all).expect("read");
            assert_eq!(all.len(), 1_000_000);
            assert!(
                all.iter()
                    .zip(0u64..)
                    .all(|(b, n)| u64::from(*b) == n % 251)
            );
            assert_eq!(*opened.lock().expect("noted"), [0]);
            for at in [700_000u64, 3, 999_990] {
                reader.seek(SeekFrom::Start(at)).expect("sought");
                let mut some = [0; 8];
                reader.read_exact(&mut some).expect("read");
                assert_eq!(some[0], (at % 251) as u8, "at {at}");
            }
            let again = opened.lock().expect("noted").len();
            assert_eq!(again == 1, seeks, "opened {again} times");
            assert_eq!(reader.seek(SeekFrom::End(0)).expect("sought"), 1_000_000);
            assert_eq!(reader.read(&mut [0; 4]).expect("the end"), 0);
        }
    }

    /// Fails once, past byte 90,000.
    struct Halts {
        inner: Counted,
        failed: Arc<Mutex<bool>>,
    }

    impl ByteStream for Halts {
        fn read(&mut self, dst: &mut [u8]) -> Result<i64, ProviderError> {
            if self.inner.at >= 90_000
                && !core::mem::replace(&mut *self.failed.lock().expect("told"), true)
            {
                return Err(areyto_api::error::gone("the disk stopped"));
            }
            self.inner.read(dst)
        }
        fn size(&mut self) -> Result<i64, ProviderError> {
            self.inner.size()
        }
        fn seek(&mut self, offset: u64) -> Result<u64, ProviderError> {
            self.inner.seek(offset)
        }
    }

    #[test]
    fn what_was_read_ahead_of_a_failure_is_not_lost_with_it() {
        let failed = Arc::new(Mutex::new(false));
        let told = Arc::clone(&failed);
        let open: Opener = Box::new(move |at| {
            let inner = Counted {
                at,
                size: 200_000,
                ends: 200_000,
                seeks: true,
            };
            Ok(Halts {
                inner,
                failed: Arc::clone(&told),
            }
            .into_object())
        });
        let mut all = Vec::new();
        let mut reader = Reader::new(open).expect("opened");
        reader
            .read_to_end(&mut all)
            .expect("asked again, it reads on");
        assert!(*failed.lock().expect("told"));
        assert_eq!(all.len(), 200_000);
        assert!(
            all.iter()
                .zip(0u64..)
                .all(|(b, n)| u64::from(*b) == n % 251)
        );
    }

    #[test]
    fn a_source_that_ends_early_is_a_failure_and_not_the_end() {
        let (mut reader, _) = reader(100_000, 70_000, true);
        let why = reader
            .read_to_end(&mut Vec::new())
            .expect_err("it is cut short");
        assert_eq!(why.to_string(), "its source ended at byte 70000 of 100000");
    }
}
