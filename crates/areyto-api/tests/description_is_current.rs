//! The committed description, `include/areyto_api.kinds.json`, is what this build describes: the document Guatiao's
//! generators read to write the kinds for other languages, so an extension needs no Rust. Regenerate it with
//!
//! ```text
//! AREYTO_WRITE_KINDS=1 cargo test -p areyto-api --test description_is_current
//! ```

use std::path::PathBuf;

use areyto_api::guatiao::library::Kind;
use areyto_api::guatiao::library::kind::{kind_document, undescribed_kinds};
use areyto_api::guatiao::{Alloc, Value};
use areyto_api::{ContentType, KINDS, PlayEvents};
use guatiao_serde::Presentation;
use guatiao_serde::text::json;

fn rendered() -> String {
    let document = kind_document(KINDS);
    let value: Value = json::from_str(&document, Alloc::rust(), Presentation::new())
        .expect("a kind's description is JSON");
    let mut text = json::to_string_pretty(&value, Presentation::new()).expect("written");
    text.push('\n');
    text
}

fn path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("include/areyto_api.kinds.json")
}

#[test]
fn the_committed_description_is_what_this_build_describes() {
    let fresh = rendered();
    if std::env::var_os("AREYTO_WRITE_KINDS").is_some() {
        std::fs::write(path(), &fresh).expect("the description is written");
    }
    let committed = std::fs::read_to_string(path()).expect("the description is committed");
    assert!(
        committed == fresh,
        "the committed description is not what this build describes. Regenerate it:\n  \
         AREYTO_WRITE_KINDS=1 cargo test -p areyto-api --test description_is_current"
    );
}

#[test]
fn every_kind_is_described_once() {
    let names = [
        "areyto_content_type",
        "areyto_metadata",
        "areyto_source",
        "areyto_vocabulary",
        "areyto_enricher",
        "areyto_converter",
        "areyto_geocoder",
        "areyto_tiles",
        "areyto_play_target",
        "areyto_byte_stream",
        "areyto_byte_sink",
        "areyto_source_access",
        "areyto_enrich_input",
        "areyto_play_session",
        "areyto_play_events",
        "areyto_output",
        "areyto_lent",
        "areyto_making",
    ];
    let document = kind_document(KINDS);
    assert_eq!(
        undescribed_kinds(&document, names).expect("a kind document"),
        Vec::<&str>::new()
    );
    assert_eq!(KINDS.len(), names.len(), "KINDS lists each kind once");
    // The check itself, on a document that leaves kinds out.
    let partial = kind_document(&[
        <dyn ContentType as Kind>::describe,
        <dyn PlayEvents as Kind>::describe,
    ]);
    assert_eq!(
        undescribed_kinds(&partial, ["areyto_content_type", "areyto_source"])
            .expect("a kind document"),
        ["areyto_source"]
    );
}
