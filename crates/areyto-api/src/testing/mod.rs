//! Contract suites and mocks, with the `testing` feature.
//!
//! Every provider of a kind passes its kind's suite: an extension's own tests call it on the provider they build
//! (`suites::content_type(&MyType::default(), &probes).assert_ok()`). The mocks are a provider of each kind, for the
//! suites' own tests and for the core's tests that need a kind without an extension.

mod folder;
pub mod http;
pub mod mocks;
pub mod suites;

use guatiao::library::ProviderError;

use crate::ByteStream;

pub use folder::Folder;

/// How much a helper reads from a stream at once.
const CHUNK: usize = 64 * 1024;

/// Reads `stream` to its end.
///
/// # Errors
///
/// The stream's own, or `internal` when it answers a negative count.
pub fn read_all(stream: &mut dyn ByteStream) -> Result<Vec<u8>, ProviderError> {
    let mut out = Vec::new();
    let mut buf = vec![0u8; CHUNK];
    loop {
        let n = stream.read(&mut buf)?;
        let n = usize::try_from(n)
            .map_err(|_| crate::error::internal("a read answered a negative count"))?;
        if n == 0 {
            return Ok(out);
        }
        out.extend_from_slice(
            buf.get(..n)
                .ok_or_else(|| crate::error::internal("a read answered more than asked"))?,
        );
    }
}
