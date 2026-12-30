//! What a play session draws for the app: a `records` target's rows a page at a time, which a live item's clock adds
//! to, and a `pages` target's units rendered to pixels. A session answers its owner and managers, not another person,
//! and nobody without `play`; its rows and pages answer in JSON and Guatiao's wire encoding alike.

mod support;

use core::sync::atomic::{AtomicU64, Ordering};

use areyto_api::guatiao::library::{Object, ProviderError};
use areyto_api::guatiao::{Bytes, FromValue, List, Map, Provider, Value};
use areyto_api::kinds::output::OutputAsk;
use areyto_api::kinds::play_target::{
    Command, Destination, Fit, PlayEvents, PlayRequest, PlaySession, PlayTarget, SessionState,
    TargetInfo,
};
use areyto_api::{error, names};
use areyto_server::plugins::PluginHost;
use serde_json::json;
use support::{Lab, both_formats};

/// How many rows the table holds now: a test adds to it as a live item's clock would.
static ROWS: AtomicU64 = AtomicU64::new(250);

/// The units the reader's item has.
const UNITS: u32 = 3;

fn info(id: &str, output: &str) -> TargetInfo {
    TargetInfo {
        id: id.to_string(),
        title: id.to_string(),
        mode: names::mode::RENDER.to_string(),
        runs_in: names::runs_in::SERVER.to_string(),
        output: Some(output.to_string()),
        right: names::right::PLAY.to_string(),
        ..TargetInfo::default()
    }
}

#[derive(Debug, Clone, Default, Provider)]
#[provider(PlayTarget, crate = ::areyto_api::guatiao, id = "test_table", name = "A table of rows")]
struct Table;

#[derive(Debug, Clone, Default, Provider)]
#[provider(PlayTarget, crate = ::areyto_api::guatiao, id = "test_reader", name = "A reader of pages")]
struct Reader;

/// A session whose rows are `{n}` from 0 and whose units are pages of one colour each.
struct Drawn;

impl PlaySession for Drawn {
    fn state(&mut self) -> Result<SessionState, ProviderError> {
        Ok(SessionState::new(names::state::PLAYING))
    }
    fn command(&mut self, command: Command) -> Result<(), ProviderError> {
        let _ = command;
        Ok(())
    }
    fn rows(&mut self, offset: u64, count: u32) -> Result<List, ProviderError> {
        let end = ROWS.load(Ordering::SeqCst).min(offset + u64::from(count));
        Ok((offset..end)
            .map(|n| {
                let mut row = Map::new();
                row.set("n", n);
                Value::from(row)
            })
            .collect())
    }
    fn render_page(
        &mut self,
        unit: u32,
        width: u32,
        height: u32,
        dst: &mut [u8],
    ) -> Result<i64, ProviderError> {
        if unit >= UNITS {
            return Err(error::bad_value(&format!("no unit {unit}")));
        }
        let size = (width * height * 4) as usize;
        for pixel in dst[..size].chunks_mut(4) {
            pixel.copy_from_slice(&[unit as u8, 1, 2, 0]);
        }
        Ok(size as i64)
    }
}

fn open() -> Result<Object<dyn PlaySession>, ProviderError> {
    Ok(Drawn.into_object())
}

impl PlayTarget for Table {
    fn describe(&self) -> Result<TargetInfo, ProviderError> {
        Ok(info("table", names::output::RECORDS))
    }
    fn destinations(&self) -> Result<Vec<Destination>, ProviderError> {
        Ok(Vec::new())
    }
    fn fit(&self, item: &Map, destination: &str) -> Result<Fit, ProviderError> {
        let _ = (item, destination);
        Ok(Fit {
            ask: Some(OutputAsk::taking(["*"])),
            ..Fit::default()
        })
    }
    fn open(
        &self,
        request: PlayRequest,
        events: Object<dyn PlayEvents>,
    ) -> Result<Object<dyn PlaySession>, ProviderError> {
        let _ = (request, events);
        open()
    }
}

impl PlayTarget for Reader {
    fn describe(&self) -> Result<TargetInfo, ProviderError> {
        Ok(info("reader", names::output::PAGES))
    }
    fn destinations(&self) -> Result<Vec<Destination>, ProviderError> {
        Ok(Vec::new())
    }
    fn fit(&self, item: &Map, destination: &str) -> Result<Fit, ProviderError> {
        let _ = (item, destination);
        Ok(Fit {
            ask: Some(OutputAsk::taking(["*"])),
            ..Fit::default()
        })
    }
    fn open(
        &self,
        request: PlayRequest,
        events: Object<dyn PlayEvents>,
    ) -> Result<Object<dyn PlaySession>, ProviderError> {
        let _ = (request, events);
        open()
    }
}

areyto_api::guatiao::local_providers!(
    id = "areyto-session-view-tests",
    version = "0.0.0",
    providers = [Table, Reader]
);

fn link(host: &mut PluginHost) {
    host.register_local("session-view-tests", library)
        .expect("linked");
}

/// A lab with one capture, a session of `target` on it started by `key`, and the session's id.
fn session(lab: &Lab, target: &str, key: &str) -> String {
    let id = lab.ids("kind:capture").remove(0);
    let started = lab.send_as(
        "POST",
        &format!("/api/v1/items/{}/play", support::item_ref(&id)),
        key,
        &json!({ "target": target }),
    );
    assert_eq!(started.status, 201, "{}", started.text());
    started.json()["session"]
        .as_str()
        .expect("a session")
        .to_string()
}

fn lab(name: &str) -> Lab {
    let lab = Lab::linking(name, link);
    lab.library(&[("one.pcap", &support::capture(true))]);
    lab.scan();
    lab
}

/// A page's pixels, read back as the bytes kind.
#[derive(FromValue)]
#[map(crate = ::areyto_api::guatiao)]
struct Pixels {
    pixels: Bytes,
}

/// A key in a group granted `read`.
fn reader(lab: &Lab, name: &str) -> String {
    let key = lab.node.access.add_key(name, &["readers"]).expect("a key");
    lab.node
        .access
        .grant("group:readers", &["read"])
        .expect("a grant");
    key
}

#[test]
fn a_records_session_answers_its_rows_a_page_at_a_time_as_they_grow() {
    let lab = lab("rows");
    let id = session(&lab, "table", &lab.admin);
    let first = both_formats(
        &lab,
        &format!("/api/v1/sessions/{id}/rows"),
        &lab.admin,
        200,
    );
    assert_eq!(first["offset"], 0);
    let rows = first["rows"].as_array().expect("rows");
    assert_eq!(rows.len(), 100, "a page unless asked for fewer");
    assert_eq!(rows[0], json!({ "n": 0 }));
    assert_eq!(rows[99], json!({ "n": 99 }));
    let some = lab
        .get(&format!("/api/v1/sessions/{id}/rows?offset=240&count=5"))
        .json();
    assert_eq!(some["offset"], 240);
    assert_eq!(
        some["rows"],
        json!([{"n": 240}, {"n": 241}, {"n": 242}, {"n": 243}, {"n": 244}])
    );
    let capped = lab
        .get(&format!("/api/v1/sessions/{id}/rows?offset=0&count=5000"))
        .json();
    assert_eq!(capped["rows"].as_array().map(Vec::len), Some(100));
    let end = both_formats(
        &lab,
        &format!("/api/v1/sessions/{id}/rows?offset=250"),
        &lab.admin,
        200,
    );
    assert_eq!(end["rows"], json!([]), "none past the end yet");
    ROWS.store(260, Ordering::SeqCst);
    let grown = lab
        .get(&format!("/api/v1/sessions/{id}/rows?offset=250"))
        .json();
    assert_eq!(grown["rows"].as_array().map(Vec::len), Some(10), "{grown}");
}

#[test]
fn a_pages_session_renders_a_unit_to_pixels() {
    let lab = lab("pages");
    let id = session(&lab, "reader", &lab.admin);
    let page = both_formats(
        &lab,
        &format!("/api/v1/sessions/{id}/pages/2?width=4&height=3"),
        &lab.admin,
        200,
    );
    assert_eq!(page["unit"], 2);
    assert_eq!(page["width"], 4);
    assert_eq!(page["height"], 3);
    assert_eq!(page["format"], "bgrx");
    let wire = lab.get_as(
        &format!("/api/v1/sessions/{id}/pages/2?width=4&height=3"),
        Some(&lab.admin),
        &[("Accept", support::WIRE)],
    );
    let value: Value = areyto_core::wire::decode(&wire.body).expect("wire bytes");
    let page = Pixels::from_value(&value).expect("pixels as bytes");
    assert_eq!(page.pixels.0.len(), 4 * 3 * 4);
    assert_eq!(&page.pixels.0[..4], &[2, 1, 2, 0]);
    let missing = lab.get(&format!("/api/v1/sessions/{id}/pages/7?width=4&height=3"));
    assert_eq!(
        missing.status,
        502,
        "the target's refusal: {}",
        missing.text()
    );
    for size in ["width=0&height=3", "width=100000&height=100000", "width=4"] {
        let refused = lab.get(&format!("/api/v1/sessions/{id}/pages/1?{size}"));
        assert_eq!(refused.status, 400, "{size}: {}", refused.text());
    }
}

#[test]
fn a_session_is_its_owners_and_managers_and_needs_play() {
    let lab = lab("session-owner");
    let ana = reader(&lab, "ana");
    let ben = reader(&lab, "ben");
    let id = session(&lab, "table", &ana);
    let rows = format!("/api/v1/sessions/{id}/rows?count=1");
    let page = format!("/api/v1/sessions/{id}/pages/0?width=1&height=1");
    assert_eq!(lab.get_as(&rows, Some(&ana), &[]).status, 200);
    assert_eq!(lab.get_as(&rows, Some(&ben), &[]).status, 404, "another's");
    assert_eq!(lab.get_as(&page, Some(&ben), &[]).status, 404, "another's");
    assert_eq!(
        lab.get_as(&rows, Some(&lab.admin), &[]).status,
        200,
        "a manager"
    );
    let nobody = lab
        .node
        .access
        .add_key("nobody", &["nobody"])
        .expect("a key");
    assert_eq!(lab.get_as(&rows, Some(&nobody), &[]).status, 403);
    assert_eq!(lab.get_as(&page, Some(&nobody), &[]).status, 403);
    assert_eq!(lab.get_as(&rows, None, &[]).status, 401);
    assert_eq!(lab.get("/api/v1/sessions/none/rows").status, 404);
    assert_eq!(
        lab.delete_as(&format!("/api/v1/sessions/{id}"), Some(&ana))
            .status,
        204
    );
    assert_eq!(lab.get_as(&rows, Some(&ana), &[]).status, 404, "stopped");
}
