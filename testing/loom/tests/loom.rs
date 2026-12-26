//! The made-up medium keeps the contracts its kinds have today.

use areyto_api::guatiao::Bytes;
use areyto_api::kinds::content_type::Probe;
use areyto_api::testing::suites;
use areyto_testing_loom::{Chart, Draft, FORMAT, Loom};

const DRAFT: &[u8] = b"LOOM 1\ntitle: Rosepath\nsett: 24\nthreading: 1 2 3 4 1 4 3 2\ntieup: 12 23 34 14\ntreadling: 1 2 3 4 1\n";

#[test]
fn a_draft_is_read_and_drawn() {
    let draft = Draft::parse(DRAFT).expect("a draft");
    assert_eq!((draft.threading.len(), draft.treadling.len()), (8, 5));
    assert_eq!(draft.shafts(), 4);
    assert_eq!(draft.row(0).as_deref(), Some("##..#..#"));
    assert_eq!(draft.row(5), None);
    assert_eq!(
        draft.chart('#'),
        "##..#..#\n.##...##\n..##.##.\n#..###..\n##..#..#\n"
    );
    assert_eq!(draft.chart('#').lines().count(), 5);
    assert_eq!(draft.chart('x').lines().next(), Some("xx..x..x"));
    assert!(Draft::parse(b"LOOM 1\nthreading: 1\ntieup: 1\ntreadling: 2\n").is_err());
    assert!(Draft::parse(b"something else").is_err());
}

#[test]
fn the_content_type_and_the_converter_pass_their_suites() {
    let probe = Probe {
        name: "rosepath.loom".to_string(),
        key: "rosepath.loom".to_string(),
        head: Some(Bytes::from(DRAFT.to_vec())),
        ..Probe::default()
    };
    suites::content_type(&Loom, &[probe]).assert_ok();
    suites::converter(&Chart, FORMAT, DRAFT).assert_ok();
}
