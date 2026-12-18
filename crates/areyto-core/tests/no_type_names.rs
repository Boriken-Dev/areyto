//! The core knows no content type: no type's name appears as a string in its source. A type's behaviour belongs in
//! its extension.

use std::fs;
use std::path::{Path, PathBuf};

/// Names that would mean the core treats one content type specially.
const TYPE_NAMES: [&str; 7] = ["video", "movie", "album", "nfo", "pcap", "comic", "photo"];

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).expect("a source directory") {
        let path = entry.expect("an entry").path();
        if path.is_dir() {
            rust_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

/// The quoted type names in `text`, case ignored.
fn quoted_type_names(text: &str) -> Vec<&'static str> {
    let lower = text.to_lowercase();
    TYPE_NAMES
        .into_iter()
        .filter(|name| lower.contains(&format!("\"{name}\"")))
        .collect()
}

#[test]
fn the_core_source_names_no_content_type() {
    let mut files = Vec::new();
    rust_files(
        &PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src"),
        &mut files,
    );
    assert!(!files.is_empty());
    let mut found = Vec::new();
    for file in files {
        let text = fs::read_to_string(&file).expect("a source file");
        for name in quoted_type_names(&text) {
            found.push(format!("{}: \"{name}\"", file.display()));
        }
    }
    assert!(
        found.is_empty(),
        "the core names a content type:\n{}",
        found.join("\n")
    );
}

#[test]
fn the_check_finds_a_quoted_name() {
    assert_eq!(quoted_type_names(r#"if kind == "Photo" {"#), ["photo"]);
    assert!(quoted_type_names("a photograph of a pcap file").is_empty());
}
