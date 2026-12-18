//! The graph: an entity two items share is one node, and every relation they report is an edge.

mod common;

use areyto_api::facets::{Entity, Relation};
use areyto_api::kinds::enricher::Enrichment;
use areyto_api::names;
use areyto_core::Store;
use areyto_core::query::Query;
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
