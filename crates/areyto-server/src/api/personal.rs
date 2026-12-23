//! A person's own state of an item: where they stopped (a time or a unit), how often they finished it, their
//! favourites, ratings and what they hid. Each person reads and writes only their own, with `view`. `PUT
//! /api/v1/items/{id}/state` replaces the whole state; `PUT /api/v1/items/{id}/state/hidden` hides the item from the
//! person's view, or brings it back, and changes nothing else.

use areyto_api::guatiao::{FromValue, Timestamp};
use areyto_core::Store as _;
use areyto_core::state::UserState;

use super::{
    Answer, ApiError, Model, Path, Person, Shared, State, answer, blocking, item_id, known, rights,
};

/// The routes, merged into the API's.
pub(super) fn routes() -> axum::Router<Shared> {
    use axum::routing::{get, put};
    axum::Router::new()
        .route("/api/v1/items/{id}/state", get(state).put(put_state))
        .route("/api/v1/items/{id}/state/hidden", put(put_hidden))
}

/// What a person's state is kept under: `person:<id>`.
pub(super) fn person_key(person: &Person) -> String {
    format!("person:{}", person.who.person)
}

/// `person`'s state of `item`, or an empty one naming them and the item.
pub(super) fn state_of(
    store: &dyn areyto_core::Store,
    person: &Person,
    item: &str,
) -> Result<UserState, ApiError> {
    let key = person_key(person);
    Ok(store.user_state(&key, item)?.unwrap_or_else(|| UserState {
        person: key,
        item: item.to_string(),
        ..UserState::default()
    }))
}

async fn state(State(node): State<Shared>, person: Person, Path(id): Path<String>) -> Answer {
    person.needs(rights::VIEW)?;
    let id = item_id(&id)?;
    blocking(move || {
        known(&node, &id)?;
        Ok(answer(state_of(&*node.store(), &person, &id)?))
    })
    .await
}

/// What a person sets of their state; the person and the item come from the request.
#[derive(Debug, Default, FromValue)]
#[map(crate = ::areyto_api::guatiao, default, deny_unknown_fields)]
struct StateBody {
    position_ms: Option<u64>,
    unit: Option<u32>,
    played: u32,
    last_played: Option<Timestamp>,
    favourite: bool,
    rating: Option<u8>,
    hidden: bool,
}

async fn put_state(
    State(node): State<Shared>,
    person: Person,
    Path(id): Path<String>,
    body: Result<Model<StateBody>, ApiError>,
) -> Answer {
    person.needs(rights::VIEW)?;
    let id = item_id(&id)?;
    let Model(body) = body?;
    if let Some(rating) = body.rating
        && !(1..=5).contains(&rating)
    {
        return Err(ApiError::BadRequest(format!(
            "a rating is 1 to 5, not {rating}"
        )));
    }
    blocking(move || {
        known(&node, &id)?;
        let state = UserState {
            person: person_key(&person),
            item: id,
            position_ms: body.position_ms,
            unit: body.unit,
            played: body.played,
            last_played: body.last_played,
            favourite: body.favourite,
            rating: body.rating,
            hidden: body.hidden,
        };
        node.store().put_user_state(&state)?;
        Ok(answer(state))
    })
    .await
}

/// `PUT /api/v1/items/{id}/state/hidden`: whether the person hid the item, alone.
#[derive(Debug, FromValue)]
#[map(crate = ::areyto_api::guatiao, deny_unknown_fields)]
struct HiddenBody {
    hidden: bool,
}

async fn put_hidden(
    State(node): State<Shared>,
    person: Person,
    Path(id): Path<String>,
    body: Result<Model<HiddenBody>, ApiError>,
) -> Answer {
    person.needs(rights::VIEW)?;
    let id = item_id(&id)?;
    let Model(body) = body?;
    blocking(move || {
        known(&node, &id)?;
        let state = node
            .store()
            .set_hidden(&person_key(&person), &id, body.hidden)?;
        Ok(answer(state))
    })
    .await
}
