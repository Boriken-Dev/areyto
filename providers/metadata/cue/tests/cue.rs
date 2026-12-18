//! The cue provider: the sheet beside an audio file found, its tracks read as timed parts, a sheet
//! for other files or that does not read told apart; and the metadata contract suite.

use areyto_api::Metadata;
use areyto_api::facets::{Selector, id};
use areyto_api::guatiao::FromValue;
use areyto_api::models::ItemRef;
use areyto_api::testing::mocks::MemorySource;
use areyto_api::testing::suites;
use areyto_metadata_cue::{Cue, places};

const SHEET: &str = "PERFORMER \"The Band\"
TITLE \"An Album\"
FILE \"Album.flac\" WAVE
  TRACK 01 AUDIO
    TITLE \"First\"
    PERFORMER \"Ana\"
    INDEX 01 00:00:00
  TRACK 02 AUDIO
    TITLE \"Second\"
    INDEX 01 04:00:00
  TRACK 03 AUDIO
    TITLE \"Third\"
    INDEX 01 08:30:00
";

#[test]
fn the_sheet_beside_a_file_is_found_by_its_stem_or_whole_name() {
    assert_eq!(
        places("music/Album.flac"),
        ["music/Album.cue", "music/Album.flac.cue"]
    );
    assert_eq!(places("Album"), ["Album.cue"]);
    let source = MemorySource::with_files([("music/Album.flac.cue", SHEET.as_bytes())]);
    let mut at = source.access(false);
    let found = Cue
        .find(ItemRef::for_key("music/Album.flac"), &mut at)
        .expect("a lookup");
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].key, "music/Album.flac.cue");
    assert_eq!(found[0].title, "An Album");
    assert!(found[0].confidence > 50);
}

#[test]
fn an_album_s_tracks_are_its_parts() {
    let source = MemorySource::with_files([("Album.cue", SHEET.as_bytes())]);
    let mut at = source.access(false);
    let item = ItemRef::for_key("Album.flac");
    let record = Cue.read(item, "Album.cue", &mut at).expect("a record");
    assert_eq!(
        record
            .fields
            .get(id::TITLE)
            .and_then(|v| String::from_value(v).ok())
            .as_deref(),
        Some("An Album")
    );
    assert_eq!(
        record
            .fields
            .get(id::PEOPLE)
            .and_then(|v| String::from_value(v).ok())
            .as_deref(),
        Some("The Band")
    );
    let selectors: Vec<Selector> = record.parts.iter().map(|p| p.selector.clone()).collect();
    assert_eq!(
        selectors,
        [
            Selector::time(0, Some(240_000)),
            Selector::time(240_000, Some(510_000)),
            Selector::time(510_000, None),
        ]
    );
    let titles: Vec<&str> = record.parts.iter().map(|p| p.title.as_str()).collect();
    assert_eq!(titles, ["First", "Second", "Third"]);
    assert!(record.parts.iter().all(|p| p.item_kind == "track"));
    assert!(
        record.parts[0]
            .facets
            .iter()
            .any(|f| f.facet == id::PEOPLE && f.source == "metadata:cue")
    );
}

#[test]
fn a_sheet_for_other_files_is_not_a_candidate() {
    // One FILE line is the album whatever it names: rippers name the .wav they wrote.
    let renamed = SHEET.replace("Album.flac", "Album.wav");
    let others = "FILE \"One.flac\" WAVE\nTRACK 01 AUDIO\nINDEX 01 00:00:00\n\
                  FILE \"Two.flac\" WAVE\nTRACK 02 AUDIO\nINDEX 01 00:00:00\n";
    let both = format!("{SHEET}FILE \"Bonus.flac\" WAVE\nTRACK 04 AUDIO\nINDEX 01 00:00:00\n");
    let source = MemorySource::with_files([
        ("a/Album.cue", renamed.as_bytes()),
        ("b/Album.cue", both.as_bytes()),
        ("c/Album.cue", others.as_bytes()),
    ]);
    let mut at = source.access(false);
    assert_eq!(
        Cue.find(ItemRef::for_key("a/Album.flac"), &mut at)
            .expect("a lookup")
            .len(),
        1
    );
    let none = Cue
        .find(ItemRef::for_key("c/Album.flac"), &mut at)
        .expect("a lookup");
    assert!(none.is_empty(), "{none:?}");
    let item = ItemRef::for_key("b/Album.flac");
    assert_eq!(Cue.find(item.clone(), &mut at).expect("a lookup").len(), 1);
    let record = Cue.read(item, "b/Album.cue", &mut at).expect("a record");
    assert_eq!(
        record.parts.len(),
        3,
        "the bonus file's track is not this file's"
    );
}

#[test]
fn a_sheet_that_does_not_read_is_a_weak_candidate_and_a_bad_value() {
    let source = MemorySource::with_files([("Album.cue", "TRACK x AUDIO\n".as_bytes())]);
    let mut at = source.access(false);
    let item = ItemRef::for_key("Album.flac");
    let found = Cue.find(item.clone(), &mut at).expect("a lookup");
    assert_eq!(found.len(), 1);
    assert!(found[0].confidence < 50);
    let refused = Cue
        .read(item, "Album.cue", &mut at)
        .expect_err("a bad sheet");
    assert_eq!(
        refused.status,
        areyto_api::guatiao::Status::GUATIAO_ERR_BAD_VALUE
    );
}

#[test]
fn a_latin_1_sheet_is_read() {
    let mut sheet = b"FILE \"Album.flac\" WAVE\nTRACK 01 AUDIO\nTITLE \"Canci".to_vec();
    sheet.extend_from_slice(&[0xF3, b'n', b'"', b'\n']);
    sheet.extend_from_slice(b"INDEX 01 00:00:00\n");
    let source = MemorySource::with_files([("Album.cue", sheet.as_slice())]);
    let mut at = source.access(false);
    let record = Cue
        .read(ItemRef::for_key("Album.flac"), "Album.cue", &mut at)
        .expect("a record");
    assert_eq!(record.parts[0].title, "Canción");
}

#[test]
fn a_key_that_is_not_a_sheet_is_refused() {
    // A sheet by its content, but not by its name.
    let source = MemorySource::with_files([("Album.txt", SHEET.as_bytes())]);
    let mut at = source.access(false);
    assert!(
        Cue.read(ItemRef::for_key("Album.flac"), "Album.txt", &mut at)
            .is_err()
    );
}

#[test]
fn the_metadata_contract_holds() {
    let source = MemorySource::with_files([("Album.cue", SHEET.as_bytes())]);
    suites::metadata(
        &Cue,
        &ItemRef::for_key("Album.flac"),
        &mut source.access(false),
    )
    .assert_ok();
}
