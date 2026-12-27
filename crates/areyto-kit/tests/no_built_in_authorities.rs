//! The system says which authorities are trusted: no list of them is compiled in, in the workspace or in the FFmpeg
//! tests' own package.

use std::fs;
use std::path::PathBuf;

/// The crate holding such a list, which an HTTP client's default features bring in.
const LIST: &str = "webpki-roots";

fn names(lock: &str, package: &str) -> bool {
    lock.lines().any(|l| l == format!("name = \"{package}\""))
}

#[test]
fn no_lock_file_names_a_built_in_list_of_authorities() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    for file in ["Cargo.lock", "testing/ffmpeg/Cargo.lock"] {
        let lock = fs::read_to_string(root.join(file)).expect(file);
        assert!(names(&lock, "rustls"), "{file} was read");
        assert!(
            !names(&lock, LIST),
            "{file} has {LIST}: `cargo tree -i {LIST}` says what brings it in"
        );
    }
}
