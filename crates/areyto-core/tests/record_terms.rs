//! The query term `@<table>.<column> <op> <value>`: a provider table's column joined to the items whose rows match,
//! by text, number and bool, beside other terms and in `not`; a term on a column the query cannot compare, or on a
//! table or column there is not, is refused by name. Runs on the backend the run chose (`AREYTO_TEST_POSTGRES_URL`).

mod common;

use areyto_api::guatiao::{FromValue, Schema, ToValue};
use areyto_api::models::{OwnRows, Record, RecordDecl};
use areyto_core::query::{Query, Term, field, op, text};
use areyto_core::{Error, LayerWrite, SqlStore, Store};
use common::*;

const TYPE: &str = "type:mock";
const TABLE: &str = "r_type_mock_shot";

/// A shot: the camera a facet's value; the rest columns of every kind the term compares, and one it does not.
#[derive(Debug, Clone, Default, PartialEq, ToValue, FromValue, Schema)]
#[map(crate = ::areyto_api::guatiao)]
struct Shot {
    #[schema(annotate("x-facet", "camera"))]
    camera: Option<String>,
    width: Option<u32>,
    ratio: Option<f64>,
    lens: Option<String>,
    raw: Option<bool>,
    #[map(default)]
    tags: Vec<String>,
}

fn shot(width: u32, ratio: f64, lens: &str, raw: bool) -> Shot {
    Shot {
        camera: Some("cam".to_string()),
        width: Some(width),
        ratio: Some(ratio),
        lens: Some(lens.to_string()),
        raw: Some(raw),
        tags: vec!["one".to_string()],
    }
}

/// Items `a`, `b`, `c` with a shot each and `d` with none.
fn shots() -> SqlStore {
    let mut s = store();
    add(&mut s, &["a", "b", "c", "d"]);
    let decl = RecordDecl::of::<Shot>("shot").expect("a schema");
    let declared = s.declare_records(TYPE, &[decl]).expect("declared");
    assert!(declared.notices.is_empty(), "{:?}", declared.notices);
    let tables = s.record_tables().expect("the tables");
    assert_eq!(
        tables.iter().map(|t| t.table.as_str()).collect::<Vec<_>>(),
        [TABLE]
    );
    for (id, row) in [
        ("a", shot(4000, 1.5, "wide/24mm", true)),
        ("b", shot(3000, 1.25, "wide/35mm", false)),
        ("c", shot(1200, 0.75, "tele/200mm", false)),
    ] {
        let write = LayerWrite {
            record: Some(Record {
                own: vec![OwnRows::of("shot", &[row]).expect("rows")],
                ..Record::default()
            }),
            ..LayerWrite::default()
        };
        let (_, notices) = s.write_record(id, TYPE, &write).expect("written");
        assert!(notices.is_empty(), "{notices:?}");
    }
    s.write_layer("a", ENRICHER, &facets(vec![common::text("label", "cat")]))
        .expect("a label");
    s
}

fn ids(s: &SqlStore, q: &str) -> Vec<String> {
    s.query(&text::parse(q).expect("a query"))
        .unwrap_or_else(|e| panic!("{q}: {e}"))
        .ids
}

fn refusal(s: &SqlStore, q: &str) -> String {
    match s.query(&text::parse(q).expect("a query")) {
        Err(Error::Invalid(why)) => why,
        other => panic!("{q}: refused as invalid, not {other:?}"),
    }
}

#[test]
fn the_text_form_names_a_table_and_a_column() {
    let q = text::parse("@r_type_mock_shot.width>=3000 @r_type_mock_shot.lens:under:wide")
        .expect("parsed");
    assert_eq!(
        q.all,
        [
            Term::new(&format!("{}{TABLE}.width", field::RECORD), op::GE, "3000"),
            Term::new(&format!("{}{TABLE}.lens", field::RECORD), op::UNDER, "wide"),
        ]
    );
}

#[test]
fn numbers_compare_with_every_comparison() {
    let s = shots();
    assert_eq!(ids(&s, "@r_type_mock_shot.width>=3000"), ["a", "b"]);
    assert_eq!(ids(&s, "@r_type_mock_shot.width>3000"), ["a"]);
    assert_eq!(ids(&s, "@r_type_mock_shot.width<3000"), ["c"]);
    assert_eq!(ids(&s, "@r_type_mock_shot.width<=3000"), ["b", "c"]);
    assert_eq!(ids(&s, "@r_type_mock_shot.width=1200"), ["c"]);
    assert_eq!(
        ids(&s, "@r_type_mock_shot.width!=1200"),
        ["a", "b", "d"],
        "an item with no row has no value equal"
    );
    assert_eq!(ids(&s, "@r_type_mock_shot.width:in:1200,4000"), ["a", "c"]);
    assert_eq!(ids(&s, "@r_type_mock_shot.ratio<1.3"), ["b", "c"]);
    assert_eq!(ids(&s, "@r_type_mock_shot.ratio=1.5"), ["a"]);
}

/// A real number against an integer column compares as a real one, on every backend; one no integer equals equals
/// none.
#[test]
fn a_real_number_compares_with_an_integer_column() {
    let s = shots();
    assert_eq!(ids(&s, "@r_type_mock_shot.width=1200.0"), ["c"]);
    assert_eq!(
        ids(&s, "@r_type_mock_shot.width=1200.5"),
        Vec::<String>::new()
    );
    assert_eq!(
        ids(&s, "@r_type_mock_shot.width!=1200.5"),
        ["a", "b", "c", "d"]
    );
    assert_eq!(ids(&s, "@r_type_mock_shot.width<3000.5"), ["b", "c"]);
    assert_eq!(ids(&s, "@r_type_mock_shot.width>=2999.5"), ["a", "b"]);
    assert_eq!(ids(&s, "@r_type_mock_shot.width:in:1200.0,3000.5"), ["c"]);
}

#[test]
fn text_and_bools_compare_and_a_column_exists() {
    let s = shots();
    assert_eq!(ids(&s, "@r_type_mock_shot.lens:wide/35mm"), ["b"]);
    assert_eq!(ids(&s, "@r_type_mock_shot.lens:under:wide"), ["a", "b"]);
    assert_eq!(
        ids(&s, "@r_type_mock_shot.lens:in:tele/200mm,wide/24mm"),
        ["a", "c"]
    );
    assert_eq!(
        ids(&s, "@r_type_mock_shot.lens!=wide/35mm"),
        ["a", "c", "d"]
    );
    assert_eq!(ids(&s, "@r_type_mock_shot.raw:true"), ["a"]);
    assert_eq!(ids(&s, "@r_type_mock_shot.raw:false"), ["b", "c"]);
    assert_eq!(ids(&s, "@r_type_mock_shot.raw!=true"), ["b", "c", "d"]);
    assert_eq!(ids(&s, "@r_type_mock_shot.lens:exists"), ["a", "b", "c"]);
}

#[test]
fn a_column_term_joins_other_terms_and_negation() {
    let s = shots();
    assert_eq!(ids(&s, "@r_type_mock_shot.width>=3000 label:cat"), ["a"]);
    assert_eq!(ids(&s, "@r_type_mock_shot.width>=3000 -label:cat"), ["b"]);
    assert_eq!(ids(&s, "-@r_type_mock_shot.lens:under:wide"), ["c", "d"]);
    let any = Query {
        any: vec![
            Term::new("@r_type_mock_shot.width", op::LT, "2000"),
            Term::new("label", op::EQ, "cat"),
        ],
        ..Query::default()
    };
    assert_eq!(s.query(&any).expect("a query").ids, ["a", "c"]);
    let counted = s
        .query(&text::parse("@r_type_mock_shot.raw:true").expect("a query"))
        .expect("a query");
    assert!(
        counted
            .counts
            .iter()
            .any(|c| c.facet == "label" && c.value == "cat" && c.count == 1),
        "the counts are the result's: {:?}",
        counted.counts
    );
}

#[test]
fn a_term_the_query_cannot_compare_is_refused_by_name() {
    let s = shots();
    let why = refusal(&s, "@r_type_none.width>=1");
    assert!(why.contains("r_type_none"), "{why}");
    let why = refusal(&s, "@r_type_mock_shot.depth>=1");
    assert!(why.contains("depth"), "{why}");
    let why = refusal(&s, "@r_type_mock_shot.camera:cam");
    assert!(why.contains("camera") && why.contains("facet"), "{why}");
    let why = refusal(&s, "@r_type_mock_shot.tags:one");
    assert!(why.contains("tags"), "{why}");
    let why = refusal(&s, "@r_type_mock_shot.item:a");
    assert!(why.contains("item"), "{why}");
    let why = refusal(&s, "@r_type_mock_shot.lens<3");
    assert!(why.contains('<') && why.contains("lens"), "{why}");
    let why = refusal(&s, "@r_type_mock_shot.width>=wide");
    assert!(why.contains("wide"), "{why}");
    let why = refusal(&s, "@r_type_mock_shot.raw:maybe");
    assert!(why.contains("maybe"), "{why}");
    let why = refusal(&s, "@r_type_mock_shot>=1");
    assert!(why.contains("<table>.<column>"), "{why}");
}

#[test]
fn a_dropped_table_is_no_longer_queried() {
    let mut s = shots();
    assert!(s.drop_records(TYPE, "shot").expect("dropped"));
    let why = refusal(&s, "@r_type_mock_shot.width>=1");
    assert!(why.contains(TABLE), "{why}");
}
