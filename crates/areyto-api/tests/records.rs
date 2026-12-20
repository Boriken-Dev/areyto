//! A provider's own table, declared from a row type, and its rows written and read as that type.

use areyto_api::guatiao::{FromValue, Map, Schema, ToValue, Value};
use areyto_api::models::{FACET_ANNOTATION, OwnRows, RecordDecl};

/// A row with a facet field and a plain one.
#[derive(Debug, Clone, Default, PartialEq, ToValue, FromValue, Schema)]
#[map(crate = ::areyto_api::guatiao)]
struct Shot {
    /// The camera, a facet's value.
    #[schema(annotate("x-facet", "camera"))]
    camera: Option<String>,
    /// Pixel width.
    width: Option<u32>,
}

#[test]
fn a_declaration_carries_its_rows_schema_and_its_settings() {
    let decl = RecordDecl::of::<Shot>("shot")
        .expect("a schema")
        .title("Shot")
        .key(&["width"])
        .index(&["camera"])
        .version(2);
    assert_eq!(decl.name, "shot");
    assert_eq!(decl.title, "Shot");
    assert_eq!(decl.schema, Shot::schema().expect("a schema"));
    assert_eq!(decl.key, ["width"]);
    assert_eq!(decl.indexes, [vec!["camera".to_string()]]);
    assert_eq!(decl.version, 2);
    let schema: &Map = (&decl.schema).try_into().expect("a map");
    let properties: &Map = schema
        .get("properties")
        .expect("properties")
        .try_into()
        .expect("a map");
    let camera: &Map = properties
        .get("camera")
        .expect("camera")
        .try_into()
        .expect("a map");
    assert_eq!(camera.get(FACET_ANNOTATION), Some(&Value::from("camera")));
}

#[test]
fn a_declaration_starts_at_version_1_and_reads_back_as_it_was_sent() {
    let decl = RecordDecl::of::<Shot>("shot").expect("a schema");
    assert_eq!(decl.version, 1);
    assert_eq!(RecordDecl::default().version, 1);
    let sent = decl.to_value().expect("a value");
    assert_eq!(RecordDecl::from_value(&sent).expect("read back"), decl);
    let mut bare = Map::new();
    bare.set("name", "shot");
    bare.set("schema", Value::from(Map::new()));
    let read = RecordDecl::from_value(&Value::from(bare)).expect("only name and schema");
    assert_eq!(read.version, 1, "an absent version is 1");
}

#[test]
fn rows_are_written_and_read_as_their_type() {
    let shots = [
        Shot {
            camera: Some("Pentax K-1".to_string()),
            width: Some(7360),
        },
        Shot::default(),
    ];
    let own = OwnRows::of("shot", &shots).expect("rows");
    assert_eq!(own.record, "shot");
    assert_eq!(own.rows.len(), 2);
    assert_eq!(own.read::<Shot>().expect("read"), shots);
}
