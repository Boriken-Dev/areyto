//! Whether items are in view for everyone: `PUT /api/v1/items/{id}/visibility` for one, `PUT /api/v1/visibility`
//! for several at once, each with `edit_metadata`. The word is `shown`, `hidden` or `temporary`, the latter with an
//! optional end (`until`); who set it and when are kept with it. Out of view is tidiness, not access: an item opened
//! by its ref answers as the rights allow, with its visibility. A person's own hiding is their state's `hidden`.

use areyto_api::guatiao::{FromValue, Timestamp, ToValue};
use areyto_core::visibility;

use super::personal::person_key;
use super::{
    Answer, ApiError, Model, Path, Person, Referenced, Shared, State, answer, blocking, detail,
    item_id, item_ref, known, rights,
};
use crate::node::{Audience, Happening, Node};

/// The routes, merged into the API's.
pub(super) fn routes() -> axum::Router<Shared> {
    use axum::routing::put;
    axum::Router::new()
        .route("/api/v1/items/{id}/visibility", put(one))
        .route("/api/v1/visibility", put(many))
}

/// `PUT /api/v1/items/{id}/visibility`: the word, and for `temporary` when it ends.
#[derive(Debug, FromValue)]
#[map(crate = ::areyto_api::guatiao, deny_unknown_fields)]
struct One {
    visibility: String,
    until: Option<Timestamp>,
}

/// `PUT /api/v1/visibility`: the items by their refs, the word, and for `temporary` when it ends; all or none.
#[derive(Debug, FromValue)]
#[map(crate = ::areyto_api::guatiao, deny_unknown_fields)]
struct Many {
    items: Vec<String>,
    visibility: String,
    until: Option<Timestamp>,
}

/// What `PUT /api/v1/visibility` answers: the items as they are now.
#[derive(Debug, ToValue)]
#[map(crate = ::areyto_api::guatiao)]
struct Set {
    items: Vec<Referenced>,
}

/// Sets `word` (and `until`) on `ids` as `person`, and tells everyone they changed.
fn set(
    node: &Node,
    person: &Person,
    ids: &[String],
    word: &str,
    until: Option<Timestamp>,
) -> Result<(), ApiError> {
    let asked = visibility::asked(word, until, &person_key(person), visibility::now()?)?;
    visibility::set(&mut *node.store(), ids, &asked)?;
    for id in ids {
        node.send(
            Audience::Everyone,
            &Happening::ItemChanged { item: item_ref(id) },
        );
    }
    Ok(())
}

async fn one(
    State(node): State<Shared>,
    person: Person,
    Path(id): Path<String>,
    body: Result<Model<One>, ApiError>,
) -> Answer {
    person.needs(rights::EDIT_METADATA)?;
    let id = item_id(&id)?;
    let Model(body) = body?;
    blocking(move || {
        set(
            &node,
            &person,
            core::slice::from_ref(&id),
            &body.visibility,
            body.until,
        )?;
        Ok(answer(detail(&node, &id, &person)?))
    })
    .await
}

async fn many(
    State(node): State<Shared>,
    person: Person,
    body: Result<Model<Many>, ApiError>,
) -> Answer {
    person.needs(rights::EDIT_METADATA)?;
    let Model(body) = body?;
    if body.items.is_empty() {
        return Err(ApiError::BadRequest("name the items to set".to_string()));
    }
    let ids = body
        .items
        .iter()
        .map(|r| item_id(r))
        .collect::<Result<Vec<_>, _>>()?;
    blocking(move || {
        set(&node, &person, &ids, &body.visibility, body.until)?;
        let items = ids
            .iter()
            .map(|id| known(&node, id).map(Referenced::from))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(answer(Set { items }))
    })
    .await
}
