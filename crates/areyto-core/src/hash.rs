//! Content hashes, for exact duplicates: bytes are bytes, whatever their type.

use areyto_api::guatiao::library::ProviderError;
use areyto_api::{ByteStream, error};
use sha2::{Digest, Sha256};

/// The prefix of a hash this module writes.
pub const SHA256: &str = "sha256:";

/// The hash of everything `stream` reads, as `sha256:<lowercase hex>`.
///
/// # Errors
///
/// What the stream answers.
pub fn of_stream(stream: &mut dyn ByteStream) -> Result<String, ProviderError> {
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = usize::try_from(stream.read(&mut buf)?)
            .map_err(|_| error::internal("a negative read"))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    let digest = hasher.finalize();
    let mut text = String::with_capacity(SHA256.len() + digest.len() * 2);
    text.push_str(SHA256);
    for byte in digest {
        text.push_str(&format!("{byte:02x}"));
    }
    Ok(text)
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
}
