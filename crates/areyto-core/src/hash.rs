//! Content hashes, for exact duplicates: bytes are bytes, whatever their type.

use areyto_api::guatiao::library::ProviderError;
use areyto_api::{ByteStream, error};
use sha2::{Digest, Sha256};

/// The prefix of a full hash.
pub const SHA256: &str = "sha256:";

/// The prefix of a sampled fingerprint.
pub const SAMPLED: &str = "sample256:";

/// The bytes a fingerprint reads at each of a large stream's start, middle and end.
pub const SAMPLE: u64 = 1024 * 1024;

/// `digest` in lowercase hex after `prefix`.
pub(crate) fn hex(prefix: &str, digest: &[u8]) -> String {
    let mut text = String::with_capacity(prefix.len() + digest.len() * 2);
    text.push_str(prefix);
    for byte in digest {
        text.push_str(&format!("{byte:02x}"));
    }
    text
}

fn read_some(stream: &mut dyn ByteStream, buf: &mut [u8]) -> Result<usize, ProviderError> {
    usize::try_from(stream.read(buf)?).map_err(|_| error::internal("a negative read"))
}

/// Feeds `hasher` up to `limit` bytes from where `stream` is; how many there were.
fn feed(
    hasher: &mut Sha256,
    stream: &mut dyn ByteStream,
    limit: u64,
) -> Result<u64, ProviderError> {
    let mut buf = vec![0u8; 64 * 1024];
    let mut fed = 0u64;
    while fed < limit {
        let want = usize::try_from((limit - fed).min(buf.len() as u64)).unwrap_or(buf.len());
        let n = read_some(stream, &mut buf[..want])?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        fed += n as u64;
    }
    Ok(fed)
}

/// The hash of everything `stream` reads, as `sha256:<lowercase hex>`.
///
/// # Errors
///
/// What the stream answers.
pub fn of_stream(stream: &mut dyn ByteStream) -> Result<String, ProviderError> {
    let mut hasher = Sha256::new();
    feed(&mut hasher, stream, u64::MAX)?;
    Ok(hex(SHA256, &hasher.finalize()))
}

/// A fingerprint of `stream` that reads at most three [`SAMPLE`]s however large it is, as
/// `sample256:<lowercase hex>`: SHA-256 of the bytes at its start, middle and end, then its size as 8 bytes
/// little-endian. A stream of at most three samples, of unknown size, or that cannot seek, is read whole, and
/// its fingerprint is SHA-256 of all its bytes then its size. Two streams of equal size that differ only outside
/// the samples share a fingerprint.
///
/// # Errors
///
/// What the stream answers, except a seek it does not support.
pub fn fingerprint(stream: &mut dyn ByteStream) -> Result<String, ProviderError> {
    let mut hasher = Sha256::new();
    let size = u64::try_from(stream.size()?).ok();
    let seeks = size.is_some_and(|s| s > 3 * SAMPLE) && stream.seek(0).is_ok();
    let total = match size {
        Some(size) if seeks => {
            for at in [0, size / 2 - SAMPLE / 2, size - SAMPLE] {
                stream.seek(at)?;
                feed(&mut hasher, stream, SAMPLE)?;
            }
            size
        }
        _ => feed(&mut hasher, stream, u64::MAX)?,
    };
    hasher.update(total.to_le_bytes());
    Ok(hex(SAMPLED, &hasher.finalize()))
}

#[cfg(test)]
mod tests {
    use areyto_api::testing::mocks::MockStream;

    use super::*;

    #[test]
    fn the_standard_vector() {
        let mut stream = MockStream::new(b"abc".to_vec());
        assert_eq!(
            of_stream(&mut stream).expect("a hash"),
            "sha256:ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    /// A stream that counts what it reads and cannot seek.
    struct Forward(MockStream, u64);

    impl ByteStream for Forward {
        fn read(&mut self, dst: &mut [u8]) -> Result<i64, ProviderError> {
            let n = self.0.read(dst)?;
            self.1 += u64::try_from(n).unwrap_or(0);
            Ok(n)
        }
        fn size(&mut self) -> Result<i64, ProviderError> {
            self.0.size()
        }
    }

    fn big(fill: u8) -> Vec<u8> {
        let mut bytes = vec![fill; usize::try_from(8 * SAMPLE).expect("fits")];
        bytes[0] = 1;
        bytes
    }

    #[test]
    fn a_small_stream_is_fingerprinted_whole() {
        let one = fingerprint(&mut MockStream::new(b"abc".to_vec())).expect("one");
        assert!(one.starts_with(SAMPLED), "{one}");
        assert_ne!(
            one,
            fingerprint(&mut MockStream::new(b"abd".to_vec())).expect("two")
        );
    }

    #[test]
    fn a_large_stream_is_read_only_at_its_samples() {
        let bytes = big(7);
        let sampled = fingerprint(&mut MockStream::new(bytes.clone())).expect("sampled");
        // A change outside the samples is not seen; one inside is, and so is the size.
        let mut outside = bytes.clone();
        outside[usize::try_from(2 * SAMPLE).expect("fits")] = 9;
        assert_eq!(
            sampled,
            fingerprint(&mut MockStream::new(outside)).expect("outside")
        );
        let mut inside = bytes.clone();
        inside[usize::try_from(4 * SAMPLE).expect("fits")] = 9;
        assert_ne!(
            sampled,
            fingerprint(&mut MockStream::new(inside)).expect("inside")
        );
        let mut longer = bytes.clone();
        longer.push(7);
        assert_ne!(
            sampled,
            fingerprint(&mut MockStream::new(longer)).expect("longer")
        );
    }

    #[test]
    fn a_stream_that_cannot_seek_is_read_whole() {
        let bytes = big(3);
        let mut forward = Forward(MockStream::new(bytes.clone()), 0);
        let whole = fingerprint(&mut forward).expect("whole");
        assert_eq!(forward.1, bytes.len() as u64);
        assert!(whole.starts_with(SAMPLED));
    }
}
