//! The made-up medium keeps the contracts its kinds have today.

use areyto_api::guatiao::library::ProviderError;
use areyto_api::guatiao::{Bytes, Map};
use areyto_api::kinds::content_type::{PageItem, Probe};
use areyto_api::kinds::output::{Next, OutputAsk, OutputItem, OutputTake, Wanted, given};
use areyto_api::testing::{mocks, read_all, suites};
use areyto_api::{ContentType, Output, cibucan, error};
use areyto_testing_loom::{CHART, Chart, Cloth, Draft, FORMAT, Loom, ROW};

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

/// The draft as a node asks an output about it, by one who takes charts.
fn probe() -> suites::OutputProbe {
    suites::OutputProbe {
        item: OutputItem {
            id: "rosepath".to_string(),
            content_type: "loom".to_string(),
            item_kind: "draft".to_string(),
            format: Some(FORMAT.to_string()),
            ..OutputItem::default()
        },
        ask: OutputAsk {
            takes: vec![OutputTake {
                piece_format: None,
                format: CHART.to_string(),
                ..OutputTake::default()
            }],
            ..OutputAsk::default()
        },
        lent: mocks::MockLent::new(DRAFT).with_outlet(&[ROW]),
    }
}

fn opened(wanted: Wanted) -> Result<String, ProviderError> {
    let probe = probe();
    let mut stream = Cloth.open(probe.item, wanted, probe.lent.lend())?;
    Ok(String::from_utf8(read_all(&mut *stream)?).expect("text"))
}

#[test]
fn the_cloth_passes_the_output_suite() {
    let mut without = probe();
    without.lent = mocks::MockLent::new(DRAFT);
    let mut other = probe();
    other.item.format = Some("text/plain".to_string());
    suites::output(&Cloth, &[probe(), without, other]).assert_ok();
}

#[test]
fn a_draft_is_offered_whole_by_pick_and_in_pieces() {
    let probe = probe();
    let offers = Cloth
        .offers(probe.item, probe.ask, probe.lent.lend())
        .expect("offers");
    let offered: Vec<_> = offers
        .offers
        .iter()
        .map(|o| (o.format.as_str(), o.given.as_str(), o.played))
        .collect();
    assert_eq!(
        offered,
        [
            (CHART, given::WHOLE, true),
            (ROW, given::UNITS, false),
            (ROW, given::PIECES, false),
        ]
    );
    assert_eq!(offers.offers[1].units, Some(5));
    assert_eq!(
        offers.offers[2].through.as_deref(),
        Some(mocks::MOCK_OUTLET)
    );
}

#[test]
fn the_chart_takes_its_option_and_no_other() {
    let chart = |options: Map| {
        opened(Wanted {
            key: "chart".to_string(),
            options,
            ..Wanted::default()
        })
    };
    assert_eq!(
        chart(Map::new()).expect("a chart"),
        "##..#..#\n.##...##\n..##.##.\n#..###..\n##..#..#\n"
    );
    let mut options = Map::new();
    options.set("lifted", "x");
    assert!(chart(options).expect("a chart").starts_with("xx..x..x\n"));
    let mut unknown = Map::new();
    unknown.set("colour", "red");
    assert!(chart(unknown).is_err_and(|e| e.status == error::bad_value("").status));
}

#[test]
fn picks_are_made_two_to_a_piece() {
    let probe = probe();
    let mut making = Cloth
        .make(
            probe.item,
            "picks".to_string(),
            "picks".to_string(),
            1,
            probe.lent.lend(),
            cibucan::flow::signal(|| {}),
        )
        .expect("a making");
    let mut made = Vec::new();
    loop {
        match making.next().expect("a piece") {
            Next::Piece { number, bytes } => made.push((number, bytes.as_ref().to_vec())),
            Next::Ended => break,
            other => panic!("{other:?}"),
        }
    }
    assert_eq!(
        made,
        [
            (1, b"..##.##.\n#..###..\n".to_vec()),
            (2, b"##..#..#\n".to_vec())
        ]
    );
}

#[test]
fn a_drafts_page_says_its_sett() {
    let probe = Probe {
        name: "rosepath.loom".to_string(),
        key: "rosepath.loom".to_string(),
        head: Some(Bytes::from(DRAFT.to_vec())),
        ..Probe::default()
    };
    let mut item = PageItem::default();
    item.item.content_type = "loom".to_string();
    item.item.facts = Loom
        .probe(&mut areyto_api::Memory::new(DRAFT.to_vec()))
        .expect("facts")
        .facts;
    suites::page(&Loom, core::slice::from_ref(&item)).assert_ok();
    let page = Loom.page(item).expect("a page");
    assert_eq!(page.badges, ["4 shafts"]);
    let sett = page
        .sections
        .iter()
        .flat_map(|s| &s.lines)
        .find(|l| l.label == "Sett");
    assert_eq!(sett.map(|l| l.text.as_str()), Some("24 ends/cm"));
    assert!(Loom.recognise(probe).expect("recognised").confidence > 0);
}
