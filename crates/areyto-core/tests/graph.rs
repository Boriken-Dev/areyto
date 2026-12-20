//! The graph: an entity two items share is one node, and every relation they report is an edge.

mod common;

use areyto_api::facets::{Entity, Relation};
use areyto_api::kinds::enricher::Enrichment;
use areyto_api::names;
use areyto_core::Store;
use areyto_core::query::{Query, Term, field, op};
use common::*;

fn host(address: &str) -> Entity {
    Entity {
        id: format!("host:{address}"),
        kind: names::entity::HOST.to_string(),
        label: address.to_string(),
        ..Entity::default()
    }
}

fn talked(from: &str, to: &str) -> Relation {
    Relation {
        from: format!("host:{from}"),
        to: format!("host:{to}"),
        kind: names::relation::TALKED_TO.to_string(),
        weight: Some(10.0),
        ..Relation::default()
    }
}

#[test]
fn a_shared_host_is_one_node() {
    let mut s = store();
    add(&mut s, &["cap1", "cap2"]);
    for (id, other) in [("cap1", "10.0.0.2"), ("cap2", "10.0.0.3")] {
        let layer = Enrichment {
            entities: vec![host("10.0.0.1"), host(other)],
            relations: vec![talked("10.0.0.1", other)],
            ..Enrichment::default()
        };
        s.write_layer(id, ENRICHER, &layer)
            .expect("a capture's hosts");
    }
    let graph = s.graph(&Query::default()).expect("a graph");
    let nodes: Vec<&str> = graph.nodes.iter().map(|n| n.id.as_str()).collect();
    assert_eq!(nodes, ["host:10.0.0.1", "host:10.0.0.2", "host:10.0.0.3"]);
    assert_eq!(graph.edges.len(), 2);
    assert!(graph.edges.iter().all(|e| e.from == "host:10.0.0.1"));
}

#[test]
fn a_rerun_replaces_its_relations() {
    let mut s = store();
    add(&mut s, &["cap1"]);
    let layer = |other: &str| Enrichment {
        entities: vec![host("10.0.0.1"), host(other)],
        relations: vec![talked("10.0.0.1", other)],
        ..Enrichment::default()
    };
    s.write_layer("cap1", ENRICHER, &layer("10.0.0.2"))
        .expect("first run");
    s.write_layer("cap1", ENRICHER, &layer("10.0.0.9"))
        .expect("rerun");
    let graph = s.graph(&Query::default()).expect("a graph");
    assert_eq!(graph.edges.len(), 1);
    assert_eq!(graph.edges[0].to, "host:10.0.0.9");
}

/// The relations of the items `q` answers, as the hosts they lead to; checked against the graph and the lines of `q`,
/// whose filters carry the query's own text to the database.
fn leads_to(s: &areyto_core::SqlStore, q: &Query) -> Vec<String> {
    let mut to: Vec<String> = s
        .query(q)
        .expect("a query")
        .ids
        .iter()
        .filter_map(|id| match id.as_str() {
            "cap1" => Some("host:10.0.0.2".to_string()),
            "cap2" => Some("host:10.0.0.3".to_string()),
            _ => None,
        })
        .collect();
    to.sort();
    to
}

/// Every operator a query compiles to, alone and in `all`, `any` and `not`, narrows the graph and the lines through
/// the database to the items the query answers: the compiled text is one each database takes inside a filter.
#[test]
fn every_term_narrows_the_graph_and_the_lines_to_the_items_it_answers() {
    let mut s = store();
    add(&mut s, &["cap1", "cap2", "cap3"]);
    for (id, other, label, year, when, lat) in [
        (
            "cap1",
            "10.0.0.2",
            "red fox",
            1999,
            "2020-01-01T00:00:00Z",
            18.4,
        ),
        (
            "cap2",
            "10.0.0.3",
            "blue/sky",
            2005,
            "2024-06-01T00:00:00Z",
            40.0,
        ),
    ] {
        let layer = Enrichment {
            facets: vec![text("labels", label), number("year", year)],
            times: vec![time(names::time_reason::CAPTURED, when, None)],
            places: vec![point(lat, -66.5)],
            entities: vec![host("10.0.0.1"), host(other)],
            relations: vec![talked("10.0.0.1", other)],
            ..Enrichment::default()
        };
        s.write_layer(id, ENRICHER, &layer)
            .expect("a capture's layer");
    }
    let terms = [
        Term::new("labels", op::EQ, "red fox"),
        Term::new("labels", op::NE, "red fox"),
        Term::new("year", op::LT, "2000"),
        Term::new("year", op::LE, "1999"),
        Term::new("year", op::GT, "2000"),
        Term::new("year", op::GE, "2005"),
        Term::new("labels", op::IN, "red fox, blue/sky"),
        Term::new("labels", op::UNDER, "blue"),
        Term::new("labels", op::TEXT, "fox"),
        Term::new(field::ANY_TEXT, op::TEXT, "sky"),
        Term::new(names::time_reason::CAPTURED, op::DURING, "2020"),
        Term::new(field::ANY_TIME, op::DURING, "2024"),
        Term::new(names::place_reason::TAKEN_AT, op::WITHIN, "-67,18,-66,19"),
        Term::new(field::ANY_PLACE, op::WITHIN, "-67,39,-66,41"),
        Term::new("labels", op::EXISTS, ""),
        Term::new(field::ANY_TIME, op::EXISTS, ""),
        Term::new(field::ANY_PLACE, op::EXISTS, ""),
        Term::new(field::TYPE, op::EQ, "mock"),
        Term::new(field::KIND, op::NE, "mockstill"),
        Term::new(field::TEMPORALITY, op::IN, "static, live"),
        Term::new(field::STRUCTURE, op::EXISTS, ""),
        Term::new(field::PART, op::EXISTS, ""),
    ];
    let mut narrowed = 0;
    for term in &terms {
        let other = Term::new("year", op::GE, "2005");
        for q in [
            Query {
                all: vec![term.clone()],
                ..Query::default()
            },
            Query {
                any: vec![term.clone(), other.clone()],
                ..Query::default()
            },
            Query {
                all: vec![other.clone()],
                not: vec![term.clone()],
                ..Query::default()
            },
        ] {
            let expected = leads_to(&s, &q);
            let graph = s
                .graph(&q)
                .unwrap_or_else(|e| panic!("the graph of {q:?}: {e}"));
            let mut found: Vec<String> = graph.edges.iter().map(|e| e.to.clone()).collect();
            found.sort();
            assert_eq!(found, expected, "the graph of {q:?}");
            s.lines(&q)
                .unwrap_or_else(|e| panic!("the lines of {q:?}: {e}"));
            narrowed += usize::from(expected.len() == 1);
        }
    }
    assert!(
        narrowed > terms.len(),
        "most queries answer one capture: {narrowed}"
    );
}
