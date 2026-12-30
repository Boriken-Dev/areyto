//! The file-system source against its contract suite and the walk it promises.

use std::fs;
use std::path::{Path, PathBuf};

use areyto_api::kinds::source::Entry;
use areyto_api::testing::{read_all, suites};
use areyto_api::{Source, names};
use areyto_source_fs::{Fs, FsConfig, check};

/// A folder under the system's temporary folder, removed when dropped.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Scratch {
        let path = std::env::temp_dir().join(format!("areyto-fs-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("a scratch folder");
        Scratch(path)
    }

    fn file(&self, key: &str, bytes: &[u8]) {
        let path = self.0.join(key);
        fs::create_dir_all(path.parent().expect("a parent")).expect("folders");
        fs::write(path, bytes).expect("a file");
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn paged(root: &Path, page: u32) -> Fs {
    Fs::try_from(FsConfig {
        root: root.to_string_lossy().into_owned(),
        page,
    })
    .expect("a source")
}

fn walk(fs: &Fs) -> (Vec<String>, usize) {
    let (mut keys, mut pages, mut cursor) = (Vec::new(), 0, String::new());
    loop {
        let page = fs.list(&cursor).expect("a page");
        pages += 1;
        keys.extend(page.entries.into_iter().map(|e| e.key));
        match page.next {
            Some(next) => {
                assert!(
                    next > cursor || cursor.is_empty(),
                    "the cursor must move on: {cursor:?} → {next:?}"
                );
                assert!(pages < 1000, "a walk that does not end");
                cursor = next;
            }
            None => return (keys, pages),
        }
    }
}

#[test]
fn passes_the_source_suite() {
    let dir = Scratch::new("suite");
    dir.file("a.txt", b"hello");
    dir.file("sub/b.bin", &[7; 300]);
    suites::source(&paged(&dir.0, 2)).assert_ok();
}

#[test]
fn a_walk_in_pages_lists_every_key_once_in_order() {
    let dir = Scratch::new("pages");
    for key in [
        "b/2.txt",
        "b/1.txt",
        "a.txt",
        "b/c/3.txt",
        "d.txt",
        "b0.txt",
    ] {
        dir.file(key, b"x");
    }
    let expected = [
        "a.txt",
        "b",
        "b/1.txt",
        "b/2.txt",
        "b/c",
        "b/c/3.txt",
        "b0.txt",
        "d.txt",
    ];
    for page in [1, 2, 3, 100] {
        let (keys, pages) = walk(&paged(&dir.0, page));
        assert_eq!(keys, expected, "pages of {page}");
        assert_eq!(
            pages,
            expected.len().div_ceil(page as usize).max(1),
            "pages of {page}"
        );
    }
}

#[test]
fn an_entry_says_where_it_is_and_what_it_is() {
    let dir = Scratch::new("entry");
    dir.file("music/album/01.flac", b"1234");
    let fs = paged(&dir.0, 10);
    let entry: Entry = fs.stat("music/album/01.flac").unwrap();
    assert_eq!(entry.parent.as_deref(), Some("music/album"));
    assert_eq!(entry.name, "01.flac");
    assert_eq!(entry.size, Some(4));
    assert!(!entry.dir);
    assert!(entry.modified.is_some());
    assert!(fs.stat("music").unwrap().dir);
}

#[test]
fn the_stamp_changes_with_the_size_or_the_modified_time() {
    let dir = Scratch::new("stamp");
    dir.file("a.txt", b"one");
    let fs = paged(&dir.0, 10);
    let first = fs.stat("a.txt").unwrap().stamp;
    dir.file("a.txt", b"three");
    let resized = fs.stat("a.txt").unwrap().stamp;
    assert_ne!(first, resized);
    let file = fs::File::options()
        .write(true)
        .open(dir.0.join("a.txt"))
        .unwrap();
    file.set_modified(std::time::UNIX_EPOCH + core::time::Duration::from_secs(1_800_000_000))
        .unwrap();
    drop(file);
    let touched = fs.stat("a.txt").unwrap().stamp;
    assert_ne!(resized, touched);
    assert_eq!(
        fs.stat("a.txt").unwrap().stamp,
        touched,
        "a stamp is stable while nothing changes"
    );
}

#[test]
fn open_at_an_offset_reads_from_there() {
    let dir = Scratch::new("offset");
    dir.file("n.txt", b"0123456789");
    let mut stream = paged(&dir.0, 10).open("n.txt", 6).unwrap();
    assert_eq!(read_all(&mut *stream).unwrap(), b"6789");
}

#[test]
fn create_then_finish_stores_and_abort_leaves_nothing() {
    let dir = Scratch::new("create");
    let fs = paged(&dir.0, 10);
    let mut sink = fs.create("new/kept.bin", 3).unwrap();
    sink.write(b"abc").unwrap();
    assert!(
        !dir.0.join("new/kept.bin").exists(),
        "nothing lands before finish"
    );
    let stored = sink.finish().unwrap();
    assert_eq!(
        (stored.key.as_str(), stored.size),
        ("new/kept.bin", Some(3))
    );
    assert_eq!(fs::read(dir.0.join("new/kept.bin")).unwrap(), b"abc");

    let mut aborted = fs.create("new/gone.bin", 3).unwrap();
    aborted.write(b"xyz").unwrap();
    aborted.abort().unwrap();
    let mut left: Vec<_> = fs::read_dir(dir.0.join("new"))
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    left.sort();
    assert_eq!(left, ["kept.bin"]);

    let dropped = fs.create("new/dropped.bin", 3).unwrap();
    drop(dropped);
    assert_eq!(
        fs::read_dir(dir.0.join("new")).unwrap().count(),
        1,
        "a write dropped unfinished leaves nothing"
    );
}

#[test]
fn keys_cannot_leave_the_root() {
    for key in [
        "",
        "/etc/passwd",
        "../x",
        "a/../../x",
        "a//b",
        "a/./b",
        "a\\b",
        "a/",
    ] {
        assert!(check(key).is_err(), "{key:?}");
    }
    assert!(check("a/b c/d.txt").is_ok());
    let dir = Scratch::new("escape");
    let fs = paged(&dir.0, 10);
    assert!(fs.open("../escape.txt", 0).is_err());
    assert!(fs.list("../x").is_err());
}

#[cfg(unix)]
#[test]
fn symbolic_links_are_neither_listed_nor_followed() {
    let dir = Scratch::new("links");
    dir.file("real.txt", b"x");
    std::os::unix::fs::symlink("/", dir.0.join("root")).unwrap();
    std::os::unix::fs::symlink(dir.0.join("real.txt"), dir.0.join("alias.txt")).unwrap();
    let (keys, _) = walk(&paged(&dir.0, 10));
    assert_eq!(keys, ["real.txt"]);
    assert!(paged(&dir.0, 10).stat("root").is_err());
}

#[cfg(unix)]
#[test]
fn extended_attributes_round_trip() {
    let dir = Scratch::new("xattr");
    dir.file("a.txt", b"x");
    let fs = paged(&dir.0, 10);
    assert!(
        fs.describe()
            .unwrap()
            .capabilities
            .iter()
            .any(|c| c == names::capability::XATTR)
    );
    fs.set_xattr("a.txt", "user.areyto.title", b"A title")
        .unwrap();
    let read = fs.xattr("a.txt").unwrap();
    let value = read.get("user.areyto.title").expect("the attribute");
    let bytes =
        <areyto_api::guatiao::Bytes as areyto_api::guatiao::FromValue>::from_value(value).unwrap();
    assert_eq!(bytes.as_ref(), b"A title");
}

#[cfg(not(unix))]
#[test]
fn extended_attributes_are_unsupported_here() {
    let dir = Scratch::new("xattr");
    dir.file("a.txt", b"x");
    let fs = paged(&dir.0, 10);
    assert!(
        !fs.describe()
            .unwrap()
            .capabilities
            .iter()
            .any(|c| c == names::capability::XATTR)
    );
    assert!(areyto_api::error::is_unsupported(
        &fs.xattr("a.txt").unwrap_err()
    ));
}

/// Only there can a file have a name that is no UTF-8.
#[cfg(target_os = "linux")]
#[test]
fn a_name_that_is_not_utf_8_is_told_with_its_folder() {
    use std::os::unix::ffi::OsStrExt as _;
    let dir = Scratch::new("odd-names");
    std::fs::create_dir(dir.0.join("sub")).unwrap();
    let odd = std::ffi::OsStr::from_bytes(b"caf\xe9.jpg");
    for path in [
        dir.0.join("a.jpg"),
        dir.0.join("sub/b.jpg"),
        dir.0.join("sub").join(odd),
    ] {
        std::fs::write(path, b"x").unwrap();
    }
    for page in [1, 2, 10] {
        let fs = paged(&dir.0, page);
        let (mut told, mut keys, mut cursor) = (Vec::new(), Vec::new(), String::new());
        loop {
            let listed = fs.list(&cursor).unwrap();
            keys.extend(listed.entries.into_iter().map(|e| e.key));
            told.extend(listed.skipped);
            match listed.next {
                Some(next) => cursor = next,
                None => break,
            }
        }
        assert_eq!(keys, ["a.jpg", "sub", "sub/b.jpg"], "pages of {page}");
        told.dedup();
        assert_eq!(told, ["sub/caf\u{fffd}.jpg"], "pages of {page}");
    }
}

#[test]
fn macos_notes_beside_a_file_are_no_files_of_their_own() {
    let dir = Scratch::new("apple-double");
    std::fs::write(dir.0.join("photo.jpg"), b"x").unwrap();
    std::fs::write(
        dir.0.join("._photo.jpg"),
        b"\x00\x05\x16\x07\x00\x02\x00\x00Mac OS X",
    )
    .unwrap();
    // Named so by a person: a file like any other.
    std::fs::write(dir.0.join("._mine.jpg"), b"\xff\xd8\xff\xe0").unwrap();
    std::fs::write(dir.0.join("._short"), b"\x00").unwrap();
    let (keys, _) = walk(&paged(&dir.0, 10));
    assert_eq!(keys, ["._mine.jpg", "._short", "photo.jpg"]);
}
