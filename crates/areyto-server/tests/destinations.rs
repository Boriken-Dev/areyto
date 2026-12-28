//! A stored secret goes only where it was meant: the settings that decide who receives one are marked, so changing one
//! does not take along a secret left as it was.

use areyto_api::guatiao::schema::{
    Bound, SchemaRef, UnredactError, destinations_changed, inline_refs, redact, unredact,
};
use areyto_api::guatiao::{FromValue as _, Map, Schema, ToValue as _, Value};
use areyto_server::config::{Database, Node, NodeSource, Worker};
use areyto_server::node::SourceSetting;
use coqui_access_ldap::LdapAccountsConfig;
use guatiao_builder::Described;

const HIDDEN: &str = "***";

fn schema_of<T: Schema>() -> Value {
    inline_refs(&T::schema().expect("a schema")).expect("no references")
}

fn read(schema: &Value) -> SchemaRef<'_> {
    SchemaRef::new(schema).expect("a schema")
}

fn map(entries: &[(&str, &str)]) -> Value {
    let mut map = Map::new();
    for (key, value) in entries {
        map.set(key, Value::from(*value));
    }
    map.into()
}

/// Each secret, or name of one, with the destination that changed under it.
fn pairs(bound: Vec<Bound>) -> Vec<(String, String)> {
    bound
        .into_iter()
        .map(|bound| (bound.key, bound.by.expect("a destination")))
        .collect()
}

fn refused(answer: Result<Value, UnredactError>) -> Vec<(String, String)> {
    match answer {
        Err(UnredactError::Refused(bound)) => pairs(bound),
        other => panic!("expected a refusal, got {}", other.is_ok()),
    }
}

fn one(key: &str, by: &str) -> Vec<(String, String)> {
    vec![(key.to_string(), by.to_string())]
}

#[test]
fn the_database_password_and_the_worker_key_do_not_follow_a_new_address() {
    let schema = schema_of::<Database>();
    let stored = Database {
        location: Some("postgres://areyto@db.lan/areyto".into()),
        password_file: Some("database.password".into()),
        ..Database::default()
    };
    let moved = Database {
        location: Some("postgres://areyto@elsewhere.lan/areyto".into()),
        ..stored.clone()
    };
    let bound = destinations_changed(
        read(&schema),
        &moved.to_value().expect("a value"),
        &stored.to_value().expect("a value"),
        HIDDEN,
    );
    assert_eq!(
        pairs(bound.expect("compared")),
        one("password_file", "location")
    );

    let schema = schema_of::<Worker>();
    let stored = Worker {
        server: Some("https://media.lan".into()),
        key_file: Some("worker.key".into()),
        ..Worker::default()
    };
    let moved = Worker {
        server: Some("http://media.lan".into()),
        ..stored.clone()
    };
    let bound = destinations_changed(
        read(&schema),
        &moved.to_value().expect("a value"),
        &stored.to_value().expect("a value"),
        HIDDEN,
    );
    assert_eq!(pairs(bound.expect("compared")), one("key_file", "server"));
}

#[test]
fn the_directory_password_does_not_follow_a_new_address() {
    let schema = schema_of::<Described<LdapAccountsConfig>>();
    let settings = |url: &str, password: &str| {
        map(&[
            ("url", url),
            ("base", "dc=example,dc=org"),
            ("bind", "cn=search,dc=example,dc=org"),
            ("bind_password", password),
        ])
    };
    let stored = settings("ldaps://directory.lan", "the search password");
    let moved = settings("ldaps://elsewhere.lan", HIDDEN);
    assert_eq!(
        refused(unredact(read(&schema), &moved, &stored, HIDDEN)),
        one("bind_password", "url")
    );

    // As `areyto.cfg` writes it: the password in a file the settings name.
    let settings = |url: &str| {
        map(&[
            ("url", url),
            ("base", "dc=example,dc=org"),
            ("bind_password_file", "directory.password"),
        ])
    };
    let bound = destinations_changed(
        read(&schema),
        &settings("ldaps://elsewhere.lan"),
        &settings("ldaps://directory.lan"),
        HIDDEN,
    );
    assert_eq!(
        pairs(bound.expect("compared")),
        one("bind_password_file", "url")
    );
}

/// A source with a login of its own, at the same address as any other.
fn source(id: &str, password: &str) -> NodeSource {
    NodeSource {
        id: id.to_string(),
        provider: "areyto_source_files".to_string(),
        settings: map(&[("address", "https://files.lan"), ("password", password)]),
    }
}

#[test]
fn a_source_keeps_its_own_secret_when_another_goes_and_loses_it_with_a_new_provider() {
    let schema = schema_of::<Node>();
    let stored = Node {
        sources: vec![source("first", "one"), source("second", "two")],
        ..Node::default()
    };
    let stored = stored.to_value().expect("a value");
    let shown = redact(read(&schema), &stored, HIDDEN).expect("shown");
    let mut form = Node::from_value(&shown).expect("a node");
    assert!(
        form.sources
            .iter()
            .all(|s| s.settings == Value::from(HIDDEN))
    );

    form.sources.remove(0);
    let submitted = form.to_value().expect("a value");
    let kept = unredact(read(&schema), &submitted, &stored, HIDDEN).expect("kept");
    let kept = Node::from_value(&kept).expect("a node");
    assert_eq!(kept.sources, [source("second", "two")]);

    form.sources[0].provider = "areyto_source_other".to_string();
    let submitted = form.to_value().expect("a value");
    assert_eq!(
        refused(unredact(read(&schema), &submitted, &stored, HIDDEN)),
        one("sources[0].settings", "sources[0].provider")
    );

    // The same of a source the catalog keeps.
    let schema = schema_of::<SourceSetting>();
    let setting = |provider: &str, settings: Value| SourceSetting {
        provider: provider.to_string(),
        settings,
        values: Vec::new(),
    };
    let stored = setting("areyto_source_files", map(&[("password", "one")]));
    let moved = setting("areyto_source_other", Value::from(HIDDEN));
    assert_eq!(
        refused(unredact(
            read(&schema),
            &moved.to_value().expect("a value"),
            &stored.to_value().expect("a value"),
            HIDDEN
        )),
        one("settings", "provider")
    );
}
