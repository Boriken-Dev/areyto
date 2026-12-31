//! Bytes in memory as a stream: what a slot that made its answer in memory hands back.

use guatiao::library::ProviderError;

use crate::{ByteStream, error};

/// Bytes in memory as a [`ByteStream`] that seeks.
#[derive(Debug, Clone, Default)]
pub struct Memory {
    bytes: Vec<u8>,
    at: usize,
}

impl Memory {
    /// A stream over `bytes`, at its start.
    pub fn new(bytes: Vec<u8>) -> Memory {
        Memory { bytes, at: 0 }
    }
}

impl ByteStream for Memory {
    fn read(&mut self, dst: &mut [u8]) -> Result<i64, ProviderError> {
        let rest = self.bytes.get(self.at..).unwrap_or_default();
        let n = rest.len().min(dst.len());
        dst[..n].copy_from_slice(&rest[..n]);
        self.at += n;
        i64::try_from(n).map_err(|_| error::internal("a read longer than i64"))
    }

    fn size(&mut self) -> Result<i64, ProviderError> {
        i64::try_from(self.bytes.len()).map_err(|_| error::internal("a size larger than i64"))
    }

    fn seek(&mut self, offset: u64) -> Result<u64, ProviderError> {
        self.at = usize::try_from(offset)
            .unwrap_or(usize::MAX)
            .min(self.bytes.len());
        Ok(self.at as u64)
    }
}
