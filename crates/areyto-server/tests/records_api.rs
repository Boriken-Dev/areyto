//! Providers' records read back over HTTP: an item's record in each layer with its own rows, the tables the catalog
//! keeps, and dropping one (`manage`), named by its name in the database or its record schema's; and the query term
//! `@<table>.<column>` over the items answer.

mod support;

use areyto_api::guatiao::{FromValue, Schema, ToValue};
use areyto_api::models::{OwnRows, Record, RecordDecl};
use areyto_core::{LayerWrite, Store};
use serde_json::json;
use support::{Lab, both_formats};

const LAYER: &str = "type:test";
const TABLE: &str = "r_type_test_shot";
const NAME: &str = "areyto:type:test/shot";

#[derive(Debug, Clone, Default, PartialEq, ToValue, FromValue, Schema)]
#[map(crate = ::areyto_api::guatiao)]
struct Shot {
    width: Option<u32>,
    lens: Option<String>,
}

/// A lab of two captures, the first with a shot row of `LAYER`'s table; the ids, the first's first.
fn shot_lab(name: &str) -> (Lab, Vec<String>) {
    let lab = Lab::with(
        name,
        &[
            ("one.pcap", &support::capture(true)),
            ("two.pcap", &support::capture(false)),
        ],
    );
    let ids = lab.ids("kind:capture");
    assert_eq!(ids.len(), 2);
    let mut store = lab.node.store();
    let decl = RecordDecl::of::<Shot>("shot").expect("a schema");
    store.declare_records(LAYER, &[decl]).expect("declared");
    let write = LayerWrite {
        record: Some(Record {
            own: vec![
                OwnRows::of(
                    "shot",
                    &[Shot {
                        width: Some(4000),
                        lens: Some("wide".to_string()),
                    }],
                )
                .expect("rows"),
            ],
            ..Record::default()
        }),
        ..LayerWrite::default()
    };
    let (_, notices) = store.write_record(&ids[0], LAYER, &write).expect("written");
    assert!(notices.is_empty(), "{notices:?}");
    drop(store);
    (lab, ids)
}

fn nobody(lab: &Lab) -> String {
    lab.node
        .access
        .add_key("nobody", &["nobody"])
        .expect("a key")
}

#[test]
fn an_items_records_are_each_layers_with_its_own_rows() {
    let (lab, ids) = shot_lab("item-records");
    let path = format!("/api/v1/items/{}/records", support::item_ref(&ids[0]));
    let body = both_formats(&lab, &path, &lab.admin, 200);
    let records = body["records"].as_array().expect("records");
    let mine = records
        .iter()
        .find(|r| r["layer"] == LAYER)
        .unwrap_or_else(|| panic!("{LAYER}: {body}"));
    assert_eq!(
        mine["record"]["own"],
        json!([{ "record": "shot", "rows": [{ "width": 4000, "lens": "wide" }] }]),
        "{mine}"
    );
    // The capture type's own row of the file, as its probe wrote it.
    let pcap = records
        .iter()
        .find(|r| r["layer"] == "type:pcap")
        .unwrap_or_else(|| panic!("type:pcap: {body}"));
    assert!(
        pcap["record"]["own"].as_array().is_some_and(|own| own
            .iter()
            .any(|o| o["record"] == "file" && o["rows"].as_array().is_some_and(|r| r.len() == 1))),
        "{pcap}"
    );
    let other = format!("/api/v1/items/{}/records", support::item_ref(&ids[1]));
    let body = both_formats(&lab, &other, &lab.admin, 200);
    assert!(
        body["records"]
            .as_array()
            .expect("records")
            .iter()
            .all(|r| r["layer"] != LAYER),
        "none of the table's: {body}"
    );
    let unknown = format!(
        "/api/v1/items/{}/records",
        support::item_ref("lab:lab:none")
    );
    assert_eq!(lab.get(&unknown).status, 404);
    assert_eq!(lab.get_as(&path, Some(&nobody(&lab)), &[]).status, 403);
    assert_eq!(lab.get_as(&path, None, &[]).status, 401);
}

#[test]
fn the_tables_are_listed_and_dropped_by_either_name_with_manage() {
    let (lab, ids) = shot_lab("record-tables");
    let body = both_formats(&lab, "/api/v1/records", &lab.admin, 200);
    let table = body["tables"]
        .as_array()
        .expect("tables")
        .iter()
        .find(|t| t["table"] == TABLE)
        .unwrap_or_else(|| panic!("{TABLE}: {body}"))
        .clone();
    assert_eq!(table["name"], NAME);
    assert_eq!(table["layer"], LAYER);
    assert_eq!(table["record"], "shot");
    assert_eq!(table["dropped"], false);
    assert!(table["schema"].is_object(), "{table}");
    // The loaded plug-ins' own tables are listed beside it.
    for name in ["areyto:type:pcap/file", "areyto:enricher:pcap-dissect/flow"] {
        assert!(
            body["tables"]
                .as_array()
                .expect("tables")
                .iter()
                .any(|t| t["name"] == name),
            "{name}: {body}"
        );
    }
    let reader = lab.node.access.add_key("ana", &["readers"]).expect("a key");
    lab.node
        .access
        .grant("group:readers", &["read"])
        .expect("a grant");
    assert_eq!(
        lab.get_as("/api/v1/records", Some(&reader), &[]).status,
        200,
        "list is enough to read"
    );
    assert_eq!(
        lab.get_as("/api/v1/records", Some(&nobody(&lab)), &[])
            .status,
        403
    );
    let path = format!("/api/v1/records/{TABLE}");
    assert_eq!(
        lab.delete_as(&path, Some(&reader)).status,
        403,
        "dropping needs manage"
    );
    assert_eq!(lab.delete_as(&path, None).status, 401);
    assert_eq!(
        lab.get(&format!(
            "/api/v1/items?q={}",
            support::escape("@r_type_test_shot.width>=4000")
        ))
        .json()["total"],
        1
    );
    assert_eq!(lab.delete_as(&path, Some(&lab.admin)).status, 204);
    let after = both_formats(&lab, "/api/v1/records", &lab.admin, 200);
    assert!(
        after["tables"]
            .as_array()
            .expect("tables")
            .iter()
            .all(|t| t["table"] != TABLE),
        "{after}"
    );
    assert_eq!(lab.delete_as(&path, Some(&lab.admin)).status, 404, "gone");
    let rows = lab
        .get(&format!(
            "/api/v1/items/{}/records",
            support::item_ref(&ids[0])
        ))
        .json();
    assert!(
        rows["records"]
            .as_array()
            .expect("records")
            .iter()
            .filter(|r| r["layer"] == LAYER)
            .all(|r| r["record"]["own"].as_array().is_none_or(Vec::is_empty)),
        "no rows left: {rows}"
    );
    // By the schema's name, which a path carries escaped.
    let (lab, _) = shot_lab("record-tables-by-name");
    let path = format!("/api/v1/records/{}", support::escape(NAME));
    assert_eq!(lab.delete_as(&path, Some(&lab.admin)).status, 204);
    assert_eq!(
        lab.delete_as("/api/v1/records/r_nothing", Some(&lab.admin))
            .status,
        404
    );
}

#[test]
fn the_items_answer_takes_a_provider_column_term() {
    let (lab, ids) = shot_lab("record-term");
    let q = |text: &str| format!("/api/v1/items?q={}", support::escape(text));
    let wide = lab.get(&q("@r_type_test_shot.lens=wide")).json();
    assert_eq!(wide["total"], 1, "{wide}");
    assert_eq!(wide["items"][0]["id"], ids[0].as_str());
    let none = lab.get(&q("@r_type_test_shot.width>4000")).json();
    assert_eq!(none["total"], 0, "{none}");
    let rest = lab
        .get(&q("kind:capture -@r_type_test_shot.width:exists"))
        .json();
    assert_eq!(rest["total"], 1, "{rest}");
    assert_eq!(rest["items"][0]["id"], ids[1].as_str());
    for (text, says) in [
        ("@r_nothing.width=1", "r_nothing"),
        ("@r_type_test_shot.depth=1", "depth"),
        ("@r_type_test_shot.width=wide", "wide"),
    ] {
        let refused = lab.get(&q(text));
        assert_eq!(refused.status, 400, "{text}: {}", refused.text());
        assert!(refused.text().contains(says), "{text}: {}", refused.text());
    }
}
