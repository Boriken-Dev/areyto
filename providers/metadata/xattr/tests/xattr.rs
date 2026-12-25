//! Extended-attribute metadata through the file-system source, and through one without them.

// Off Unix the tests of what only it has are left out, and what only they use is left idle.
#![cfg_attr(not(unix), allow(dead_code, unused_imports))]

use areyto_api::guatiao::library::ProviderError;
use areyto_api::guatiao::{FromValue, List, Map, Value};
use areyto_api::kinds::source::Entry;
use areyto_api::models::{ItemRef, Record};
use areyto_api::testing::mocks::MemorySource;
use areyto_api::{Metadata, Source, SourceAccess, error};
use areyto_metadata_xattr::{PREFIX, Xattr};

/// A source lent as the core lends one: every call passes through.
struct Lent<S>(S);

impl<S: Source> SourceAccess for Lent<S> {
    fn list_dir(&mut self, _: &str) -> Result<Vec<Entry>, ProviderError> {
        Err(error::unsupported("not needed here"))
    }
    fn stat(&mut self, key: &str) -> Result<Entry, ProviderError> {
        self.0.stat(key)
    }
    fn read(&mut self, key: &str, offset: u64, dst: &mut [u8]) -> Result<i64, ProviderError> {
        self.0.open(key, offset)?.read(dst)
    }
    fn write(&mut self, key: &str, bytes: &[u8]) -> Result<(), ProviderError> {
        self.0.write(key, bytes)
    }
    fn xattr(&mut self, key: &str) -> Result<Map, ProviderError> {
        self.0.xattr(key)
    }
    fn set_xattr(&mut self, key: &str, name: &str, value: &[u8]) -> Result<(), ProviderError> {
        self.0.set_xattr(key, name, value)
    }
}

fn item(key: &str) -> ItemRef {
    ItemRef::for_key(key)
}

#[test]
fn a_source_without_attributes_answers_unsupported() {
    let source = MemorySource::with_files([("a.txt", b"x".as_slice())]);
    let mut at = source.access(true);
    let e = Xattr.find(item("a.txt"), &mut at).unwrap_err();
    assert!(error::is_unsupported(&e), "{e}");
    let e = Xattr.read(item("a.txt"), "a.txt", &mut at).unwrap_err();
    assert!(error::is_unsupported(&e), "{e}");
}

#[cfg(unix)]
mod on_unix {
    use std::fs;
    use std::path::PathBuf;

    use areyto_api::testing::suites;
    use areyto_source_fs::Fs;

    use super::*;

    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Scratch {
            let path =
                std::env::temp_dir().join(format!("areyto-xattr-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).expect("a scratch folder");
            fs::write(path.join("film.mkv"), b"x").expect("a file");
            Scratch(path)
        }

        fn lent(&self) -> Lent<Fs> {
            Lent(Fs::new(&self.0).expect("a source"))
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn title(record: &Record) -> Option<String> {
        record
            .fields
            .get("title")
            .and_then(|v| String::from_value(v).ok())
    }

    #[test]
    fn passes_the_metadata_suite() {
        let dir = Scratch::new("suite");
        let mut at = dir.lent();
        at.set_xattr("film.mkv", &format!("{PREFIX}title"), b"Suite")
            .unwrap();
        suites::metadata(&Xattr, &item("film.mkv"), &mut at).assert_ok();
    }

    #[test]
    fn a_title_set_through_the_fs_source_reads_back() {
        let dir = Scratch::new("title");
        let mut at = dir.lent();
        assert!(
            Xattr.find(item("film.mkv"), &mut at).unwrap().is_empty(),
            "nothing to find yet"
        );
        at.set_xattr("film.mkv", "user.areyto.title", b"Film Title")
            .unwrap();
        let found = Xattr.find(item("film.mkv"), &mut at).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(
            (found[0].key.as_str(), found[0].title.as_str()),
            ("film.mkv", "Film Title")
        );
        let record = Xattr.read(item("film.mkv"), "film.mkv", &mut at).unwrap();
        assert_eq!(title(&record).as_deref(), Some("Film Title"));
    }

    #[test]
    fn write_then_read_round_trips_and_says_what_it_skipped() {
        let dir = Scratch::new("write");
        let mut at = dir.lent();
        let mut fields = Map::new();
        fields.set("title", "Written");
        fields.set("year", 2010_i64);
        let mut genres = List::new();
        genres.push("drama");
        fields.set("genre", genres);
        let record = Record {
            fields,
            ..Record::default()
        };
        let written = Xattr.write(item("film.mkv"), record, &mut at).unwrap();
        assert_eq!(written.keys, ["film.mkv"]);
        assert_eq!(written.notices.len(), 1, "{:?}", written.notices);
        assert_eq!(written.notices[0].subject.as_deref(), Some("genre"));
        let back = Xattr.read(item("film.mkv"), "film.mkv", &mut at).unwrap();
        assert_eq!(title(&back).as_deref(), Some("Written"));
        assert_eq!(
            back.fields
                .get("year")
                .and_then(|v| String::from_value(v).ok())
                .as_deref(),
            Some("2010")
        );
    }

    #[test]
    fn desktop_attributes_are_read() {
        let dir = Scratch::new("desktop");
        let mut at = dir.lent();
        at.set_xattr("film.mkv", "user.xdg.comment", b"A summary")
            .unwrap();
        at.set_xattr("film.mkv", "user.xdg.tags", b"one, two")
            .unwrap();
        at.set_xattr("film.mkv", "user.dublincore.creator", b"Someone")
            .unwrap();
        let record = Xattr.read(item("film.mkv"), "film.mkv", &mut at).unwrap();
        assert_eq!(
            record
                .fields
                .get("summary")
                .and_then(|v| String::from_value(v).ok())
                .as_deref(),
            Some("A summary")
        );
        let labels = record
            .fields
            .get("labels")
            .and_then(|v| Vec::<String>::from_value(v).ok());
        assert_eq!(labels, Some(vec!["one".to_string(), "two".to_string()]));
        assert_eq!(record.people[0].name, "Someone");
        let _: &Value = record.fields.get("labels").expect("labels");
    }
}
