//! A `ByteStream` read through `std::io`.

use std::io::{self, Read, Seek, SeekFrom};

use areyto_api::testing::mocks::MockStream;
use areyto_api::{ByteStream, error};
use areyto_kit::{Reader, from_io};

#[test]
fn reads_forward_and_seeks_from_each_end() {
    let mut stream = MockStream::new(b"0123456789".to_vec());
    let mut reader = Reader::new(&mut stream);
    let mut two = [0; 2];
    reader.read_exact(&mut two).unwrap();
    assert_eq!(&two, b"01");
    assert_eq!(reader.position(), 2);
    assert_eq!(reader.seek(SeekFrom::Current(3)).unwrap(), 5);
    reader.read_exact(&mut two).unwrap();
    assert_eq!(&two, b"56");
    assert_eq!(reader.seek(SeekFrom::End(-1)).unwrap(), 9);
    let mut rest = Vec::new();
    reader.read_to_end(&mut rest).unwrap();
    assert_eq!(rest, b"9");
    assert_eq!(reader.seek(SeekFrom::Start(0)).unwrap(), 0);
    assert_eq!(reader.size().unwrap(), Some(10));
}

#[test]
fn a_seek_before_the_start_is_refused() {
    let mut stream = MockStream::new(b"abc".to_vec());
    let mut reader = Reader::new(&mut stream);
    let e = reader.seek(SeekFrom::Current(-1)).unwrap_err();
    assert_eq!(e.kind(), io::ErrorKind::InvalidInput);
}

/// A stream that can only be read forward.
struct Forward(MockStream);

impl ByteStream for Forward {
    fn read(&mut self, dst: &mut [u8]) -> Result<i64, areyto_api::guatiao::library::ProviderError> {
        self.0.read(dst)
    }
    fn size(&mut self) -> Result<i64, areyto_api::guatiao::library::ProviderError> {
        Ok(-1)
    }
    fn seek(&mut self, _: u64) -> Result<u64, areyto_api::guatiao::library::ProviderError> {
        Err(error::unsupported("seek"))
    }
}

#[test]
fn a_stream_without_seek_reads_forward_and_says_seek_is_unsupported() {
    let mut stream = Forward(MockStream::new(b"abc".to_vec()));
    let mut reader = Reader::new(&mut stream);
    let mut all = Vec::new();
    reader.read_to_end(&mut all).unwrap();
    assert_eq!(all, b"abc");
    assert_eq!(
        reader.seek(SeekFrom::Start(0)).unwrap_err().kind(),
        io::ErrorKind::Unsupported
    );
    assert_eq!(
        reader.seek(SeekFrom::End(0)).unwrap_err().kind(),
        io::ErrorKind::Unsupported
    );
    assert_eq!(reader.size().unwrap(), None);
}

#[test]
fn io_errors_keep_their_meaning() {
    assert!(error::is_unsupported(&from_io(&io::Error::new(
        io::ErrorKind::Unsupported,
        "x"
    ))));
    let missing = from_io(&io::Error::new(io::ErrorKind::NotFound, "no such key"));
    assert!(missing.to_string().contains("no such key"), "{missing}");
}

#[test]
fn a_key_of_a_lent_source_reads_and_seeks() {
    use areyto_api::testing::mocks::MemorySource;
    use areyto_kit::KeyReader;

    let source = MemorySource::with_files([("a/b.bin", b"0123456789".as_slice())]);
    let mut access = source.access(false);
    let mut reader = KeyReader::new(&mut access, "a/b.bin");
    let mut two = [0; 2];
    reader.read_exact(&mut two).unwrap();
    assert_eq!((&two, reader.position()), (b"01", 2));
    assert_eq!(reader.seek(SeekFrom::End(-3)).unwrap(), 7);
    let mut rest = Vec::new();
    reader.read_to_end(&mut rest).unwrap();
    assert_eq!(rest, b"789");

    let mut missing = KeyReader::new(&mut access, "nope");
    let e = missing.read(&mut two).unwrap_err();
    assert_eq!(e.kind(), io::ErrorKind::NotFound);
    assert_eq!(
        from_io(&e).status,
        error::not_found("x").status,
        "the meaning survives the round trip"
    );
}
