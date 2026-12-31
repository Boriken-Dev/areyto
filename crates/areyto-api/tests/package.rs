//! What ships with the crate stays usable: the API header reads in any agent's context, every feature is documented,
//! and no process-wide state appears unnoticed.

use std::fs;
use std::path::{Path, PathBuf};

fn manifest() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

/// Longer lines are cut or dropped by the tools that load a header into a model's context.
const LONGEST_HEADER_LINE: usize = 1500;

#[test]
fn the_shipped_header_has_no_overlong_line() {
    let text = fs::read_to_string(manifest().join("AGENTS.md")).expect("the crate ships AGENTS.md");
    for (index, line) in text.lines().enumerate() {
        let chars = line.chars().count();
        assert!(
            chars <= LONGEST_HEADER_LINE,
            "AGENTS.md:{} has {chars} characters",
            index + 1
        );
    }
}

/// The names under `[features]` in the manifest, but `default`.
fn features() -> Vec<String> {
    let manifest = fs::read_to_string(manifest().join("Cargo.toml")).expect("Cargo.toml");
    manifest
        .lines()
        .skip_while(|line| line.trim() != "[features]")
        .skip(1)
        .take_while(|line| !line.trim_start().starts_with('['))
        .filter_map(|line| {
            line.split_once('=')
                .map(|(name, _)| name.trim().to_string())
        })
        .filter(|name| !name.is_empty() && !name.starts_with('#') && name != "default")
        .collect()
}

#[test]
fn every_feature_is_documented_in_the_readme_and_the_header() {
    let features = features();
    assert!(
        features.contains(&"testing".to_string()),
        "the manifest was read: {features:?}"
    );
    for doc in ["README.md", "AGENTS.md"] {
        let text = fs::read_to_string(manifest().join(doc)).expect("a shipped document");
        for feature in &features {
            assert!(
                text.contains(&format!("| `{feature}` |")),
                "{doc}'s feature table does not list `{feature}`"
            );
        }
    }
}

/// Process-wide state, by file and what it is for. A new entry needs a `///` doc saying why it cannot be a value
/// passed in.
const STATICS: &[(&str, &str)] = &[(
    "src/testing/folder.rs",
    "the number that keeps two test folders of one process apart",
)];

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

/// Whether `line` declares process-wide state.
fn declares_state(line: &str) -> bool {
    let code = line.trim_start();
    if code.starts_with("//") {
        return false;
    }
    let declaration = code
        .trim_start_matches("pub(crate) ")
        .trim_start_matches("pub ");
    declaration.starts_with("static ")
        || code.contains("OnceLock")
        || code.contains("LazyLock")
        || code.contains("thread_local!")
}

#[test]
fn process_wide_state_is_only_what_the_allowlist_names() {
    let mut files = Vec::new();
    rust_files(&manifest().join("src"), &mut files);
    let mut found = Vec::new();
    for file in files {
        let text = fs::read_to_string(&file).expect("a source file");
        let name = file
            .strip_prefix(manifest())
            .expect("under the crate")
            .to_string_lossy()
            .replace('\\', "/");
        for (index, line) in text.lines().enumerate() {
            if declares_state(line) && !STATICS.iter().any(|(f, _)| *f == name) {
                found.push(format!("{name}:{}: {}", index + 1, line.trim()));
            }
        }
    }
    assert!(
        found.is_empty(),
        "process-wide state not in STATICS:\n{}",
        found.join("\n")
    );
}

#[test]
fn the_state_check_sees_each_form() {
    for line in [
        "static X: u8 = 0;",
        "pub static X: u8 = 0;",
        "pub(crate) static X: u8 = 0;",
        "static X: OnceLock<u8> = OnceLock::new();",
        "thread_local! { static X: u8 = 0; }",
    ] {
        assert!(declares_state(line), "{line}");
    }
    for line in [
        "// static X",
        "fn f() -> &'static str {",
        "pub const STATIC: &str = \"static\";",
    ] {
        assert!(!declares_state(line), "{line}");
    }
}
