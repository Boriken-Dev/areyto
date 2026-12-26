//! A medium nobody has, weaving drafts (`testing/loom`), added to a node as a library and nothing else: what the
//! node does with it today, and, marked ignored, what it does not do yet, each with what is missing as its reason.
//!
//! The server's sources say nothing of drafts.

mod support;

use serde_json::{Value, json};
use support::{Answer, Lab};

const DRAFT: &[u8] = b"LOOM 1\ntitle: Rosepath\nsett: 24\nthreading: 1 2 3 4 1 4 3 2\ntieup: 12 23 34 14\ntreadling: 1 2 3 4 1\n";
const FORMAT: &str = "text/x-loom-draft";
const ROW: &str = "text/x-loom-row";
const CHART: &str = "text/x-loom-chart";
/// The draft's whole drawdown.
const DRAWDOWN: &str = "##..#..#\n.##...##\n..##.##.\n#..###..\n##..#..#\n";

/// A node with the medium's library and one draft, scanned.
fn lab(name: &str) -> Lab {
    let lab = Lab::with_the_made_up(name);
    lab.library(&[("rosepath.loom", DRAFT)]);
    let report = lab.scan();
    assert_eq!(report["new"].as_array().map(Vec::len), Some(1), "{report}");
    lab
}

/// The draft's address.
fn item(lab: &Lab) -> String {
    let ids = lab.ids("type:loom");
    assert_eq!(ids.len(), 1, "{ids:?}");
    format!("/api/v1/items/{}", support::item_ref(&ids[0]))
}

fn page(lab: &Lab) -> Value {
    let page = lab.get(&item(lab));
    assert_eq!(page.status, 200, "{}", page.text());
    page.json()
}

/// What an ask answers a client that takes `takes`.
fn ask(lab: &Lab, takes: &[&str]) -> Value {
    let takes: Vec<Value> = takes.iter().map(|f| json!({ "format": f })).collect();
    let asked = lab.post(
        &format!("{}/playback", item(lab)),
        &json!({ "takes": takes }),
    );
    assert_eq!(asked.status, 200, "{}", asked.text());
    asked.json()
}

/// The bytes at the address a choice of an ask names.
fn follow(lab: &Lab, choice: &Value) -> Answer {
    lab.get_as(choice["path"].as_str().expect("a path"), None, &[])
}

fn choice<'a>(answer: &'a Value, format: &str) -> Option<&'a Value> {
    answer["choices"]
        .as_array()?
        .iter()
        .find(|c| c["format"] == format)
}

#[test]
fn the_library_brings_its_type_its_facets_and_its_measures() {
    let lab = lab("loom-types");
    let types = lab.get("/api/v1/types").json();
    let loom = types["types"]
        .as_array()
        .expect("types")
        .iter()
        .find(|t| t["id"] == "loom")
        .unwrap_or_else(|| panic!("no loom in {types}"));
    assert_eq!(loom["title"], "Weaving drafts");
    let titles: Vec<&str> = loom["facets"]
        .as_array()
        .expect("facets")
        .iter()
        .filter_map(|f| f["title"].as_str())
        .collect();
    assert_eq!(titles, ["Ends", "Picks", "Shafts", "Sett"]);
    assert_eq!(
        loom["item_kinds"][0]["detail"],
        json!(["ends", "picks", "shafts", "sett"])
    );
}

#[test]
fn a_file_of_it_is_recognised_and_shown() {
    let lab = lab("loom-shown");
    let page = page(&lab);
    assert_eq!(page["item"]["title"], "Rosepath", "{page}");
    assert_eq!(page["item"]["item_kind"], "draft");
    assert_eq!(page["item"]["format"], FORMAT);
    assert_eq!(page["item"]["shape"]["sequence"]["unit"], "pick");
    assert_eq!(page["item"]["shape"]["sequence"]["count"], 5);
    let values = page["values"].to_string();
    for measure in ["ends", "picks", "shafts", "sett"] {
        assert!(values.contains(measure), "{measure} in {values}");
    }
    assert_eq!(lab.ids("type:loom ends>=8 sett=24").len(), 1);
    let listed = lab.get("/api/v1/items?q=type:loom").json();
    let columns = listed["items"][0]["values"].to_string();
    assert!(
        columns.contains("ends") && columns.contains("picks"),
        "{columns}"
    );
}

#[test]
fn it_is_given_whole_and_pick_by_pick() {
    let lab = lab("loom-given");
    let item = item(&lab);
    let whole = lab.get(&format!("{item}/stream"));
    assert_eq!(whole.status, 200, "{}", whole.text());
    assert_eq!(whole.header("content-type"), Some(FORMAT));
    assert_eq!(whole.body, DRAFT);
    let pick = lab.get(&format!("{item}/units/1"));
    assert_eq!(pick.status, 200, "{}", pick.text());
    assert_eq!(pick.header("content-type"), Some(ROW));
    assert_eq!(pick.text(), ".##...##");
    assert_eq!(lab.get(&format!("{item}/units/5")).status, 404);
}

#[test]
fn an_ask_offers_it_as_it_is_and_the_offer_is_served() {
    let lab = lab("loom-asked");
    let asked = ask(&lab, &[FORMAT]);
    let original = choice(&asked, FORMAT).unwrap_or_else(|| panic!("{asked}"));
    assert_eq!(original["how"], "original");
    assert_eq!(original["takes"], true);
    assert_eq!(follow(&lab, original).body, DRAFT);
}

#[test]
fn its_converter_is_listed() {
    let lab = lab("loom-converter");
    let listed = lab.get("/api/v1/conversions").json();
    let found = listed["conversions"]
        .as_array()
        .expect("conversions")
        .iter()
        .any(|c| c["from"] == FORMAT && c["to"] == CHART);
    assert!(found, "{listed}");
}

#[test]
fn the_library_taken_out_the_node_still_runs() {
    let lab = lab("loom-gone").without_the_made_up("loom-gone");
    let types = lab.get("/api/v1/types").json().to_string();
    assert!(!types.contains("Weaving"), "{types}");
    assert_eq!(lab.get("/readyz").status, 200);
    let item = item(&lab);
    assert_eq!(page(&lab)["item"]["title"], "Rosepath");
    assert_eq!(lab.get(&format!("{item}/stream")).body, DRAFT);
    assert_eq!(lab.get(&format!("{item}/units/0")).status, 404);
    lab.scan();
    assert_eq!(lab.get("/readyz").status, 200);
}

// ---- What a library cannot bring yet. ----

#[test]
#[ignore = "phase 2: no kind lets a provider say what it gives an item in; phase 3: no address lists it"]
fn what_it_can_be_given_in_is_listed() {
    let lab = lab("loom-outputs");
    let listed = lab.get(&format!("{}/outputs", item(&lab)));
    assert_eq!(listed.status, 200, "{}", listed.text());
    let listed = listed.json().to_string();
    for format in [FORMAT, ROW, CHART] {
        assert!(listed.contains(format), "{format} in {listed}");
    }
}

#[test]
#[ignore = "phase 3: an item has no address that takes its format in the query"]
fn each_format_is_served_by_query() {
    let lab = lab("loom-query");
    let item = item(&lab);
    for (format, body) in [
        (FORMAT, String::from_utf8_lossy(DRAFT).into_owned()),
        (CHART, DRAWDOWN.to_string()),
    ] {
        let answer = lab.get(&format!(
            "{item}/content?format={}",
            support::escape(format)
        ));
        assert_eq!(answer.status, 200, "{format}: {}", answer.text());
        assert_eq!(answer.header("content-type"), Some(format));
        assert_eq!(answer.text(), body);
    }
}

#[test]
#[ignore = "phase 3: an item has no address that chooses its format by the Accept header"]
fn each_format_is_served_by_accept() {
    let lab = lab("loom-accept");
    let item = item(&lab);
    let answer = lab.get_as(
        &format!("{item}/content"),
        Some(&lab.admin),
        &[("Accept", CHART)],
    );
    assert_eq!(answer.status, 200, "{}", answer.text());
    assert_eq!(answer.header("content-type"), Some(CHART));
    assert_eq!(answer.text(), DRAWDOWN);
}

#[test]
#[ignore = "phase 3: a converter a library brings is listed and never run: an ask offers none of what it makes"]
fn an_ask_is_offered_what_its_converter_makes() {
    let lab = lab("loom-chart");
    let asked = ask(&lab, &[CHART]);
    let chart = choice(&asked, CHART).unwrap_or_else(|| panic!("{asked}"));
    assert_eq!(follow(&lab, chart).text(), DRAWDOWN);
}

#[test]
#[ignore = "phase 4: the core takes every fixed unit for a picture and offers pages as JPEG the library never writes"]
fn an_ask_offers_only_what_its_library_gives() {
    let lab = lab("loom-pictures");
    let asked = ask(&lab, &["image/png"]);
    for offered in asked["choices"].as_array().expect("choices") {
        let format = offered["format"].as_str().unwrap_or_default();
        assert!(
            [FORMAT, ROW, CHART].contains(&format),
            "{format} in {asked}"
        );
    }
}

#[test]
#[ignore = "phase 2: no kind says a piece made on demand; phase 3: no address serves one a library names"]
fn pieces_are_made_on_demand() {
    let lab = lab("loom-pieces");
    let listed = lab.get(&format!("{}/outputs", item(&lab)));
    assert_eq!(listed.status, 200, "{}", listed.text());
    assert!(listed.text().contains("pieces"), "{}", listed.text());
}

#[test]
#[ignore = "phase 2: no kind declares the options of what an item is given in; phase 3: no address takes them"]
fn an_output_takes_its_options() {
    let lab = lab("loom-options");
    let answer = lab.get(&format!(
        "{}/content?format={}&lifted=x",
        item(&lab),
        support::escape(CHART)
    ));
    assert_eq!(answer.status, 200, "{}", answer.text());
    assert_eq!(answer.text(), DRAWDOWN.replace('#', "x"));
}

#[test]
#[ignore = "phase 2: a type cannot say its page's details as sections of titled lines"]
fn its_page_shows_the_types_own_sections() {
    let lab = lab("loom-sections");
    let page = page(&lab);
    let sections = page["sections"]
        .as_array()
        .unwrap_or_else(|| panic!("no sections in {page}"));
    assert!(
        sections
            .iter()
            .any(|s| s.to_string().contains("24 ends/cm")),
        "{page}"
    );
}
