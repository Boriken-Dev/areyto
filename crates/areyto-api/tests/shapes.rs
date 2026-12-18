//! A book and a comic, exactly: each kind of book or comic written as a `Shape` crosses as a Guatiao value and back
//! unchanged, and the value is one its own schema accepts. A shape a newer extension writes with a word this build
//! does not know is kept, and reported.

use areyto_api::guatiao::schema::{SchemaRef, validate_map};
use areyto_api::guatiao::{FromValue, Schema, ToValue};
use areyto_api::shape::{
    self, SequenceShape, Shape, TocEntry, UnitFlags, direction, layout, spreads, structure,
    temporality, unit,
};

fn sequence(unit: &str, layout: &str, direction: &str, spreads: &str) -> SequenceShape {
    SequenceShape {
        unit: unit.to_string(),
        layout: layout.to_string(),
        direction: direction.to_string(),
        spreads: spreads.to_string(),
        ..SequenceShape::default()
    }
}

fn shape(sequence: SequenceShape, toc: Vec<TocEntry>) -> Shape {
    Shape {
        temporality: temporality::STATIC.to_string(),
        structure: structure::SEQUENCE.to_string(),
        sequence: Some(sequence),
        toc,
        ..Shape::default()
    }
}

/// The columns of the table: an EPUB book, a scanned PDF, a comic issue, a manga chapter.
fn books_and_comics() -> Vec<(&'static str, Shape)> {
    let toc = vec![
        TocEntry {
            label: "One".to_string(),
            unit_index: 0,
        },
        TocEntry {
            label: "Two".to_string(),
            unit_index: 7,
        },
    ];
    let mut comic = sequence(
        unit::PAGE,
        layout::FIXED,
        direction::LTR,
        spreads::PAIRS_AFTER_COVER,
    );
    comic.count = Some(24);
    comic.units = vec![
        UnitFlags {
            index: 0,
            cover: true,
            ..UnitFlags::default()
        },
        UnitFlags {
            index: 11,
            double: true,
            ..UnitFlags::default()
        },
    ];
    let mut manga = comic.clone();
    manga.direction = direction::RTL.to_string();
    vec![
        (
            "epub book",
            shape(
                sequence(
                    unit::SECTION,
                    layout::REFLOWABLE,
                    direction::LTR,
                    spreads::NONE,
                ),
                toc.clone(),
            ),
        ),
        (
            "scanned pdf book",
            shape(
                sequence(unit::PAGE, layout::FIXED, direction::LTR, spreads::NONE),
                toc.clone(),
            ),
        ),
        ("comic issue", shape(comic, toc.clone())),
        ("manga chapter", shape(manga, toc)),
    ]
}

#[test]
fn each_book_and_comic_shape_round_trips_and_fits_its_schema() {
    let schema = Shape::schema().expect("a shape has a schema");
    let schema = SchemaRef::new(&schema).expect("the schema reads as one");
    for (name, shape) in books_and_comics() {
        let value = shape.to_value().expect("a shape is a value");
        validate_map(schema, &value)
            .unwrap_or_else(|e| panic!("{name}: the schema refuses its own shape: {e:?}"));
        let back = Shape::from_value(&value)
            .unwrap_or_else(|e| panic!("{name}: does not read back: {e:?}"));
        assert_eq!(back, shape, "{name}");
        assert!(shape.check().is_empty(), "{name}: {:?}", shape.check());
    }
}

#[test]
fn the_manga_reads_right_to_left_and_the_comic_left_to_right() {
    let shapes = books_and_comics();
    let direction_of = |i: usize| shapes[i].1.sequence.as_ref().map(|s| s.direction.clone());
    assert_eq!(direction_of(2).as_deref(), Some(direction::LTR));
    assert_eq!(direction_of(3).as_deref(), Some(direction::RTL));
}

#[test]
fn an_unknown_temporality_is_kept_reported_and_presented_as_static() {
    let mut shape = books_and_comics().remove(0).1;
    shape.temporality = "ephemeral".to_string();
    let back = Shape::from_value(&shape.to_value().expect("a value"))
        .expect("an unknown word still reads");
    assert_eq!(back.temporality, "ephemeral");
    assert_eq!(back.presented_temporality(), shape::temporality::STATIC);
    let notices = back.check();
    assert_eq!(notices.len(), 1, "{notices:?}");
    assert!(notices[0].text.contains("ephemeral"), "{notices:?}");
}

#[test]
fn a_sequence_without_its_detail_is_reported() {
    let mut shape = books_and_comics().remove(0).1;
    shape.sequence = None;
    assert_eq!(shape.check().len(), 1, "{:?}", shape.check());
}
