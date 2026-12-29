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
const INDEX: &str = "text/x-loom-index";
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
    assert_eq!(
        choice(&asked, CHART).expect("a chart")["limits"],
        json!({"ends": 8, "picks": 5, "shafts": 4, "sett": 24})
    );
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
    let row = lab.get(&format!(
        "{item}/content?format={}&unit=1",
        support::escape(ROW)
    ));
    assert_eq!(row.status, 200, "{}", row.text());
    assert_eq!(row.header("content-type"), Some(ROW));
    assert_eq!(row.text(), ".##...##\n");
}

#[test]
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
fn an_ask_is_offered_what_its_converter_makes() {
    let lab = lab("loom-chart");
    let asked = ask(&lab, &[CHART]);
    let chart = choice(&asked, CHART).unwrap_or_else(|| panic!("{asked}"));
    assert_eq!(follow(&lab, chart).text(), DRAWDOWN);
}

#[test]
fn an_ask_offers_only_what_its_library_gives() {
    let lab = lab("loom-pictures");
    let asked = ask(&lab, &["image/png"]);
    for offered in asked["choices"].as_array().expect("choices") {
        let format = offered["format"].as_str().unwrap_or_default();
        assert!(
            [FORMAT, ROW, CHART, INDEX].contains(&format),
            "{format} in {asked}"
        );
    }
}

#[test]
fn pieces_are_made_on_demand() {
    let lab = lab("loom-pieces");
    let listed = lab.get(&format!("{}/outputs", item(&lab)));
    assert_eq!(listed.status, 200, "{}", listed.text());
    let choices = listed.json();
    let offer = choices["offers"]
        .as_array()
        .expect("offers")
        .iter()
        .find(|entry| entry["given"] == "pieces")
        .expect("pieces");
    let redirect = lab.get(offer["path"].as_str().expect("an address"));
    assert_eq!(redirect.status, 303, "{}", redirect.text());
    let entry = redirect.header("location").expect("an entry");
    let head = lab.head(entry);
    assert_eq!(head.status, 200);
    assert_eq!(head.header("content-type"), Some(INDEX));
    assert!(head.body.is_empty());
    let index = lab.get_as(entry, None, &[]);
    assert_eq!(index.status, 200, "{}", index.text());
    assert_eq!(index.header("content-type"), Some(INDEX));
    let (root, _) = entry.rsplit_once('/').expect("an outlet address");
    let first = index.text().lines().next().unwrap_or_default().to_string();
    let path = format!("{root}/{first}");
    let head = lab.head(&path);
    assert_eq!(head.status, 200);
    assert_eq!(head.header("content-type"), Some(ROW));
    assert!(head.body.is_empty());
    let piece = lab.get_as(&path, None, &[]);
    assert_eq!(piece.status, 200, "{}", piece.text());
    assert_eq!(piece.header("content-type"), Some(ROW));
    assert_eq!(piece.text(), "##..#..#\n.##...##\n");
}

#[test]
fn an_output_takes_its_options() {
    let lab = lab("loom-options");
    let path = format!(
        "{}/content?format={}&lifted=x",
        item(&lab),
        support::escape(CHART)
    );
    let answer = lab.get(&path);
    assert_eq!(answer.status, 200, "{}", answer.text());
    assert_eq!(answer.text(), DRAWDOWN.replace('#', "x"));
    let numeric_glyph = lab.get(&path.replace("lifted=x", "lifted=0"));
    assert_eq!(numeric_glyph.status, 200, "{}", numeric_glyph.text());
    assert_eq!(numeric_glyph.text(), DRAWDOWN.replace('#', "0"));
}

#[test]
fn its_page_shows_the_types_own_sections() {
    let lab = lab("loom-sections");
    let page = page(&lab);
    let sections = page["page"]["sections"]
        .as_array()
        .unwrap_or_else(|| panic!("no sections in {page}"));
    assert!(
        sections
            .iter()
            .any(|s| s.to_string().contains("24 ends/cm")),
        "{page}"
    );
}

#[test]
fn the_format_query_wins_and_accept_weights_and_exclusions_apply() {
    let lab = lab("loom-weighted");
    let root = format!("{}/content", item(&lab));
    let weighted = format!("{CHART};q=0.2, {FORMAT};q=0.9");
    let answer = lab.get_as(&root, Some(&lab.admin), &[("Accept", &weighted)]);
    assert_eq!(
        answer.header("content-type"),
        Some(FORMAT),
        "{}",
        answer.text()
    );
    let forced = format!("{root}?format={}", support::escape(CHART));
    let answer = lab.get_as(&forced, Some(&lab.admin), &[("Accept", &weighted)]);
    assert_eq!(
        answer.header("content-type"),
        Some(CHART),
        "{}",
        answer.text()
    );
    assert_eq!(answer.header("vary"), Some("Accept"));
    let excluded = format!("{FORMAT};q=0, */*;q=1");
    let answer = lab.get_as(&root, Some(&lab.admin), &[("Accept", &excluded)]);
    assert_eq!(
        answer.header("content-type"),
        Some(CHART),
        "{}",
        answer.text()
    );
    let missing = lab.get_as(
        &root,
        Some(&lab.admin),
        &[("Accept", "application/x-unavailable")],
    );
    assert_eq!(missing.status, 406);
    assert_eq!(missing.json()["original"]["format"], FORMAT);
    for field in [
        "limit.no_such_limit",
        "track.no_such_track",
        "no_such_option",
    ] {
        let refused = lab.get(&format!("{forced}&{field}=1"));
        assert_eq!(refused.status, 400, "{}", refused.text());
        assert!(refused.text().contains("no_such_"), "{}", refused.text());
    }
}

#[test]
fn head_and_conditional_reads_report_the_original_without_its_body() {
    let lab = lab("loom-head");
    let root = format!("{}/content", item(&lab));
    let head = lab.head(&root);
    assert_eq!(head.status, 200);
    assert!(head.body.is_empty());
    assert_eq!(
        head.header("content-length"),
        Some(DRAFT.len().to_string().as_str())
    );
    let tag = head.header("etag").expect("an ETag");
    let unchanged = lab.get_as(&root, Some(&lab.admin), &[("If-None-Match", tag)]);
    assert_eq!(unchanged.status, 304);
    let range = lab.get_as(&root, Some(&lab.admin), &[("Range", "bytes=0-3")]);
    assert_eq!(range.status, 206);
    assert_eq!(range.body, b"LOOM");
    let matching = lab.get_as(
        &root,
        Some(&lab.admin),
        &[("Range", "bytes=0-3"), ("If-Range", tag)],
    );
    assert_eq!(matching.status, 206);
    assert_eq!(matching.body, b"LOOM");
    for validator in [
        "\"other\"",
        &format!("W/{tag}"),
        "Sun, 06 Nov 1994 08:49:37 GMT",
    ] {
        let whole = lab.get_as(
            &root,
            Some(&lab.admin),
            &[("Range", "bytes=0-3"), ("If-Range", validator)],
        );
        assert_eq!(whole.status, 200, "{validator}");
        assert_eq!(whole.body, DRAFT);
    }
}

fn outlet_entry(lab: &Lab, key: &str) -> String {
    let path = format!("{}/content?format={}", item(lab), support::escape(INDEX));
    let entry = lab.get_as(&path, Some(key), &[]);
    assert_eq!(entry.status, 303, "{}", entry.text());
    entry.header("location").expect("an entry").to_string()
}

#[test]
fn the_ticket_checks_its_item_and_each_request_checks_its_rights() {
    let lab = lab("loom-piece-rights");
    let entry = outlet_entry(&lab, &lab.admin);
    let other = entry.replace(
        &item(&lab),
        &format!("/api/v1/items/{}", support::item_ref("different")),
    );
    assert_eq!(lab.get_as(&other, None, &[]).status, 401);
    lab.node
        .access
        .grant("group:watchers", &["read", "play.stream"])
        .expect("rights");
    lab.node
        .access
        .add_password("ana", "a long secret phrase", &["watchers"])
        .expect("an account");
    let signed = lab.request(
        "POST",
        "/api/v1/sign-in",
        None,
        &[],
        &json!({
            "name": "ana", "password": "a long secret phrase"
        }),
    );
    assert_eq!(signed.status, 200, "{}", signed.text());
    let token = signed.json()["data"]["token"]
        .as_str()
        .expect("the session's token")
        .to_string();
    let entry = outlet_entry(&lab, &token);
    let (root, _) = entry.rsplit_once('/').expect("entry");
    assert_eq!(
        lab.get_as(&format!("{root}/picks/0"), None, &[]).status,
        200
    );
    assert_eq!(lab.delete_as("/api/v1/sign-in", Some(&token)).status, 204);
    assert_eq!(
        lab.get_as(&format!("{root}/picks/1"), None, &[]).status,
        401
    );
    let key = lab
        .node
        .access
        .add_key("reader", &["watchers"])
        .expect("a key");
    let entry = outlet_entry(&lab, &key);
    let (root, _) = entry.rsplit_once('/').expect("entry");
    assert_eq!(
        lab.get_as(&format!("{root}/picks/0"), None, &[]).status,
        200
    );
    lab.remove_grant("group:watchers");
    assert_eq!(
        lab.get_as(&format!("{root}/picks/1"), None, &[]).status,
        401
    );
}

#[test]
fn unsafe_address_parts_are_refused_before_the_outlet_sees_them() {
    use core::time::Duration;
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpStream;
    let lab = lab("loom-piece-address");
    let entry = outlet_entry(&lab, &lab.admin);
    let valid = entry.split('/').collect::<Vec<_>>();
    let status = |path: &str| {
        let mut socket = TcpStream::connect(lab.server.addr()).expect("loopback server");
        socket
            .set_read_timeout(Some(Duration::from_secs(5)))
            .expect("a timeout");
        write!(
            socket,
            "GET {path} HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {}\r\nConnection: close\r\n\r\n",
            lab.admin
        )
        .expect("request");
        let mut line = String::new();
        BufReader::new(socket)
            .read_line(&mut line)
            .expect("a status");
        line.split_whitespace()
            .nth(1)
            .unwrap_or_default()
            .to_string()
    };
    assert_eq!(status(&entry), "200");
    let long = "a".repeat(5000);
    for at in [4, 6, 7, 8, 9] {
        for unsafe_part in ["..", "%2e", "%2f", "%5c", long.as_str()] {
            let mut changed = valid.clone();
            changed[at] = unsafe_part;
            let path = changed.join("/");
            assert_eq!(
                status(&path),
                "400",
                "part {at}, {} bytes",
                unsafe_part.len()
            );
        }
    }
    // The item's reference in the other two addresses.
    for unsafe_part in ["..", "%2e", "%2f", "%5c", long.as_str()] {
        let content = status(&format!("/api/v1/items/{unsafe_part}/content"));
        assert_eq!(content, "400", "content, {} bytes", unsafe_part.len());
        let outputs = status(&format!("/api/v1/items/{unsafe_part}/outputs"));
        assert_eq!(outputs, "404", "outputs, {} bytes", unsafe_part.len());
    }
}
