//! An item, as the catalog holds it.

use areyto_api::shape::Shape;

/// One item of the catalog: content of any type, known to the core only by its type's and kind's ids and its shape.
#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    /// Its id.
    pub id: String,
    /// Its content type's id.
    pub content_type: String,
    /// Its item kind's id.
    pub item_kind: String,
    /// Its shape.
    pub shape: Shape,
    /// What to show, when known.
    pub title: Option<String>,
}

impl Item {
    /// An item with no title.
    pub fn new(id: &str, content_type: &str, item_kind: &str, shape: Shape) -> Item {
        Item {
            id: id.to_string(),
            content_type: content_type.to_string(),
            item_kind: item_kind.to_string(),
            shape,
            title: None,
        }
    }
}
