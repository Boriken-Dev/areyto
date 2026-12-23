//! A person's parts of an item: entries they make from a run of its chapters or from a slice of their own, change
//! and delete. A provider's parts are theirs to report; the API refuses to change them.

use areyto_api::facets::Selector;
use areyto_api::guatiao::FromValue;
use areyto_core::{Item, parts};
use axum::http::StatusCode;
use axum::response::IntoResponse as _;

use super::personal::person_key;
use super::{
    Answer, ApiError, Model, Path, Person, Shared, State, answer, answer_with, blocking, detail,
    item_id, item_ref, known, rights,
};
use crate::node::{Audience, Happening};

/// `POST /api/v1/items/{id}/parts`: a part of the whole `id`, from the chapters `first` to `last` (positions from
/// 0, both included) or from `selector`, of the whole's item kind unless `item_kind` says another.
#[derive(Debug, FromValue)]
#[map(crate = ::areyto_api::guatiao, deny_unknown_fields)]
pub(super) struct NewPart {
    title: String,
    first: Option<u32>,
    last: Option<u32>,
    selector: Option<Selector>,
    item_kind: Option<String>,
}

/// `PATCH /api/v1/items/{id}` on a person's part: its new title, and its new slice by chapters of its whole or by
/// `selector`; what is not said stays.
#[derive(Debug, FromValue)]
#[map(crate = ::areyto_api::guatiao, deny_unknown_fields)]
pub(super) struct PartEdit {
    title: Option<String>,
    first: Option<u32>,
    last: Option<u32>,
    selector: Option<Selector>,
}

/// The slice a request names inside `whole`: the one `selector` says, or the union of its chapters `first` to
/// `last`; `None` when it names neither.
fn slice(
    whole: &Item,
    first: Option<u32>,
    last: Option<u32>,
    selector: Option<Selector>,
) -> Result<Option<Selector>, ApiError> {
    match (first, last, selector) {
        (None, None, selector) => Ok(selector),
        (Some(first), Some(last), None) => {
            let chapters = whole.shape.chapters();
            if first > last {
                return Err(ApiError::BadRequest(format!(
                    "the first chapter, {first}, is after the last, {last}"
                )));
            }
            let run = chapters
                .get(first as usize..=last as usize)
                .ok_or_else(|| {
                    ApiError::BadRequest(format!(
                        "chapters {first} to {last} are not all there: the item has {}",
                        chapters.len()
                    ))
                })?;
            let slices: Vec<Selector> = run.iter().map(|c| c.selector.clone()).collect();
            areyto_api::selector::union(&slices)
                .map(Some)
                .map_err(|e| ApiError::BadRequest(e.to_string()))
        }
        (Some(_), Some(_), Some(_)) => Err(ApiError::BadRequest(
            "say the chapters (first and last) or a selector, not both".to_string(),
        )),
        _ => Err(ApiError::BadRequest(
            "a run of chapters needs both first and last".to_string(),
        )),
    }
}

pub(super) async fn make(
    State(node): State<Shared>,
    person: Person,
    Path(id): Path<String>,
    body: Result<Model<NewPart>, ApiError>,
) -> Answer {
    person.needs(rights::EDIT_METADATA)?;
    let id = item_id(&id)?;
    let Model(body) = body?;
    if body.title.trim().is_empty() {
        return Err(ApiError::BadRequest("a part needs a title".to_string()));
    }
    blocking(move || {
        let whole = known(&node, &id)?;
        let Some(selector) = slice(&whole, body.first, body.last, body.selector)? else {
            return Err(ApiError::BadRequest(
                "say the chapters (first and last) or a selector".to_string(),
            ));
        };
        let made = {
            let built = node.built();
            let mut store = node.store();
            let made = parts::create_of(
                &mut *store,
                built.providers(),
                &person_key(&person),
                &id,
                &body.title,
                selector,
                body.item_kind.as_deref(),
            )?;
            node.scheduler().queue_new(
                &mut *store,
                built.providers(),
                core::slice::from_ref(&made.id),
            )?;
            made
        };
        node.send(
            Audience::Everyone,
            &Happening::ItemAdded {
                item: item_ref(&made.id),
            },
        );
        Ok(answer_with(
            StatusCode::CREATED,
            detail(&node, &made.id, &person)?,
        ))
    })
    .await
}

/// The part `id`, when `person` made it: `409` for another's, a provider's included; `404` for no item, `400` for a
/// whole.
fn made_by(node: &super::Node, person: &Person, id: &str) -> Result<Item, ApiError> {
    let part = known(node, id)?;
    match &part.part_of {
        Some(o) if o.layer == person_key(person) => Ok(part),
        Some(o) => Err(ApiError::Conflict(format!(
            "{id} was made by '{}': only its maker changes it, and a provider's part changes when the provider runs again",
            o.layer
        ))),
        None => Err(ApiError::BadRequest(format!("{id} is not a part"))),
    }
}

pub(super) async fn edit(
    State(node): State<Shared>,
    person: Person,
    Path(id): Path<String>,
    body: Result<Model<PartEdit>, ApiError>,
) -> Answer {
    person.needs(rights::EDIT_METADATA)?;
    let id = item_id(&id)?;
    let Model(body) = body?;
    blocking(move || {
        let part = made_by(&node, &person, &id)?;
        let whole = known(&node, part.parent.as_deref().unwrap_or_default())?;
        let selector = slice(&whole, body.first, body.last, body.selector)?;
        {
            let built = node.built();
            let mut store = node.store();
            parts::edit(
                &mut *store,
                built.providers(),
                &person_key(&person),
                &id,
                body.title.as_deref(),
                selector,
            )?;
        }
        node.send(
            Audience::Everyone,
            &Happening::ItemChanged {
                item: item_ref(&id),
            },
        );
        Ok(answer(detail(&node, &id, &person)?))
    })
    .await
}

pub(super) async fn remove(
    State(node): State<Shared>,
    person: Person,
    Path(id): Path<String>,
) -> Answer {
    person.needs(rights::EDIT_METADATA)?;
    let id = item_id(&id)?;
    blocking(move || {
        let part = made_by(&node, &person, &id)?;
        parts::delete(&mut *node.store(), &person_key(&person), &id)?;
        if let Some(whole) = part.parent {
            node.send(
                Audience::Everyone,
                &Happening::ItemChanged {
                    item: item_ref(&whole),
                },
            );
        }
        Ok(StatusCode::NO_CONTENT.into_response())
    })
    .await
}
