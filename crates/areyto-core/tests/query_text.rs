//! The search box's text form parses to the same query as its JSON form.

use areyto_api::guatiao::{Alloc, FromValue};
use areyto_core::query::{Query, Term, op, text};
use guatiao_serde::Presentation;
use guatiao_serde::text::json;

fn from_json(source: &str) -> Query {
    let value = json::from_str(source, Alloc::rust(), Presentation::new()).expect("JSON");
    Query::from_value(&value).expect("a query")
}

#[test]
fn the_text_form_is_its_json() {
    let parsed =
        text::parse("type:mock protocol:under:eth/ipv4 captured:during:2026-12").expect("parses");
    let expected = from_json(
        r#"{"all": [
            {"facet": "type", "op": "=", "value": "mock"},
            {"facet": "protocol", "op": "under", "value": "eth/ipv4"},
            {"facet": "captured", "op": "during", "value": "2026-12"}
        ]}"#,
    );
    assert_eq!(parsed, expected);
}

#[test]
fn quotes_comparisons_negation_and_bare_words() {
    let parsed = text::parse(r#"type:comic writer:"Brian K. Vaughan" volume>=2 -label:cat saga"#)
        .expect("parses");
    assert_eq!(
        parsed,
        Query {
            all: vec![
                Term::new("type", op::EQ, "comic"),
                Term::new("writer", op::EQ, "Brian K. Vaughan"),
                Term::new("volume", op::GE, "2"),
                Term::new("*", op::TEXT, "saga"),
            ],
            not: vec![Term::new("label", op::EQ, "cat")],
            ..Query::default()
        }
    );
}

#[test]
fn a_value_may_hold_colons_and_exists_needs_none() {
    let parsed = text::parse("time:during:2026-12-01..2026-12-31 gps:exists").expect("parses");
    assert_eq!(
        parsed.all,
        [
            Term::new("time", op::DURING, "2026-12-01..2026-12-31"),
            Term::new("gps", op::EXISTS, ""),
        ]
    );
    let colons = text::parse("url:http://a:8080/x").expect("parses");
    assert_eq!(colons.all, [Term::new("url", op::EQ, "http://a:8080/x")]);
}

#[test]
fn an_unterminated_quote_is_refused() {
    assert!(text::parse(r#"writer:"Brian"#).is_err());
}
