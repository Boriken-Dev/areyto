//! Cue sheets: tracks with their titles, performers and starts, per file, as parts timed to the
//! next track; what is not a sheet is a bad value naming its line, never a panic.

use areyto_api::facets::{Selector, id};
use areyto_api::guatiao::FromValue;
use areyto_api::guatiao::Status;
use areyto_kit::cue::{self, Track};

const SHEET: &str = "\u{feff}PERFORMER \"The Band\"
REM GENRE Folk
TITLE \"An Album\"
FILE \"album.flac\" WAVE
  TRACK 01 AUDIO
    TITLE \"First\"
    PERFORMER \"Ana\"
    INDEX 01 00:00:00
  TRACK 02 AUDIO
    TITLE \"Second\"
    INDEX 00 03:10:00
    INDEX 01 03:12:37
    INDEX 02 03:40:00
  track 03 audio
    title Third
    index 01 300:00:74
";

fn text(values: &[areyto_api::facets::FacetValue], facet: &str) -> Vec<String> {
    values
        .iter()
        .filter(|v| v.facet == facet)
        .filter_map(|v| String::from_value(&v.value).ok())
        .collect()
}

#[test]
fn a_sheet_reads_its_album_and_tracks() {
    let sheet = cue::parse(SHEET).expect("a sheet");
    assert_eq!(sheet.title.as_deref(), Some("An Album"));
    assert_eq!(sheet.performer.as_deref(), Some("The Band"));
    assert_eq!(sheet.files.len(), 1);
    assert_eq!(sheet.files[0].name, "album.flac");
    assert_eq!(
        sheet.files[0].tracks,
        [
            Track {
                number: 1,
                title: Some("First".to_string()),
                performer: Some("Ana".to_string()),
                start_ms: 0
            },
            Track {
                number: 2,
                title: Some("Second".to_string()),
                performer: None,
                // INDEX 01, not INDEX 00: 3:12 and 37 frames of 1/75 s.
                start_ms: 192_493
            },
            Track {
                number: 3,
                title: Some("Third".to_string()),
                performer: None,
                // Past 255 minutes, and the last frame of a second.
                start_ms: 18_000_986
            },
        ]
    );
}

#[test]
fn each_track_is_a_part_timed_to_the_next() {
    let sheet = cue::parse(SHEET).expect("a sheet");
    let parts = cue::parts(
        cue::tracks_of(&sheet, "music/Album.FLAC"),
        "track",
        "metadata:cue",
    );
    let selectors: Vec<Selector> = parts.iter().map(|p| p.selector.clone()).collect();
    assert_eq!(
        selectors,
        [
            Selector::time(0, Some(192_493)),
            Selector::time(192_493, Some(18_000_986)),
            Selector::time(18_000_986, None),
        ]
    );
    let keys: Vec<&str> = parts.iter().map(|p| p.key.as_str()).collect();
    assert_eq!(keys, ["1", "2", "3"]);
    assert!(parts.iter().all(|p| p.item_kind == "track"));
    assert_eq!(parts[0].title, "First");
    assert_eq!(text(&parts[0].facets, id::TITLE), ["First"]);
    assert_eq!(text(&parts[0].facets, id::PEOPLE), ["Ana"]);
    assert!(text(&parts[1].facets, id::PEOPLE).is_empty());
    assert!(parts[0].facets.iter().all(|f| f.source == "metadata:cue"));
    assert_eq!(parts[2].positions[0].axis, "track");
    assert_eq!(parts[2].positions[0].index, "3");
}

#[test]
fn a_sheet_of_several_files_gives_each_file_its_tracks() {
    let sheet = cue::parse(
        "FILE \"one.flac\" WAVE\nTRACK 1 AUDIO\nINDEX 01 00:00:00\nFILE \"two.flac\" WAVE\n\
         TRACK 2 AUDIO\nTITLE Untitled\nINDEX 01 00:00:00\nTRACK 3 AUDIO\nINDEX 01 01:00:00\n",
    )
    .expect("a sheet");
    let two = cue::tracks_of(&sheet, "music/TWO.FLAC");
    assert_eq!(two.iter().map(|t| t.number).collect::<Vec<_>>(), [2, 3]);
    assert!(cue::tracks_of(&sheet, "three.flac").is_empty());
    let parts = cue::parts(two, "track", "type:audio");
    assert_eq!(
        parts[1].title, "Track 3",
        "a track with no title is named by its number"
    );
}

#[test]
fn a_sheet_embedded_without_a_file_line_is_one_file() {
    let sheet =
        cue::parse("TRACK 01 AUDIO\nINDEX 01 00:00:00\nTRACK 02 AUDIO\nINDEX 01 00:30:00\n")
            .expect("a sheet");
    assert_eq!(cue::tracks_of(&sheet, "anything.flac").len(), 2);
}

#[test]
fn what_is_not_a_sheet_is_a_bad_value_naming_its_line() {
    for (bad, line) in [
        ("TRACK x AUDIO\nINDEX 01 00:00:00", "line 1"),
        ("TRACK 1 AUDIO\nINDEX 01 00:61:00", "line 2"),
        ("TRACK 1 AUDIO\nINDEX 01 00:00:75", "line 2"),
        ("TRACK 1 AUDIO\nINDEX 01 0:0", "line 2"),
        ("TRACK 1 AUDIO\nINDEX 01 00:60:00", "line 2"),
        ("TRACK 1 AUDIO\nINDEX 01 00:00:00:00", "line 2"),
        ("INDEX 01 00:00:00", "line 1"),
        (
            "TRACK 1 AUDIO\nTITLE x\nTRACK 2 AUDIO\nINDEX 01 00:00:00",
            "track 1",
        ),
        ("TITLE \"Nothing\"\n", "no track"),
        ("", "no track"),
    ] {
        let refused = cue::parse(bad).expect_err(bad);
        assert_eq!(refused.status, Status::GUATIAO_ERR_BAD_VALUE, "{bad}");
        assert!(refused.to_string().contains(line), "{bad}: {refused}");
    }
}
