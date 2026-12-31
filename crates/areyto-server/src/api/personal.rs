//! A person's own state of an item: where they stopped (a time or a unit), how often they finished it, their
//! favourites, ratings and what they hid; and their log of what they played. Each person reads and writes only their
//! own, with `view`. `PUT /api/v1/items/{id}/state` replaces the whole state; `PUT
//! /api/v1/items/{id}/state/hidden` hides the item from the person's view, or brings it back, and `PUT
//! /api/v1/items/{id}/state/place` keeps where they are in it, and their log with it; each of those two changes
//! nothing else of the state.

use areyto_api::guatiao::{FromValue, Timestamp, ToValue};
use areyto_core::Store as _;
use areyto_core::state::{Place, Play, UserState};
use axum::extract::rejection::QueryRejection;
use axum::http::StatusCode;
use axum::response::IntoResponse as _;

use super::{
    Answer, ApiError, Model, PAGE, Params, Path, Person, Shared, State, answer, blocking, item_id,
    item_ref, known, rights,
};

/// The routes, merged into the API's.
pub(super) fn routes() -> axum::Router<Shared> {
    use axum::routing::{delete, get, put};
    axum::Router::new()
        .route("/api/v1/plays", get(plays).delete(remove_plays))
        .route("/api/v1/plays/{id}", delete(remove_play))
        .route("/api/v1/items/{id}/state", get(state).put(put_state))
        .route("/api/v1/items/{id}/state/hidden", put(put_hidden))
        .route("/api/v1/items/{id}/state/place", put(put_place))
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

/// `PUT /api/v1/items/{id}/state/place`: where the person is in the item, or that they played it to its end.
#[derive(Debug, Default, FromValue)]
#[map(crate = ::areyto_api::guatiao, default, deny_unknown_fields)]
struct PlaceBody {
    position_ms: Option<u64>,
    unit: Option<u32>,
    finished: bool,
}

async fn put_place(
    State(node): State<Shared>,
    person: Person,
    Path(id): Path<String>,
    body: Result<Model<PlaceBody>, ApiError>,
) -> Answer {
    person.needs(rights::VIEW)?;
    let id = item_id(&id)?;
    let Model(body) = body?;
    let place = if !body.finished {
        Place::At {
            position_ms: body.position_ms,
            unit: body.unit,
        }
    } else if body.position_ms.is_none() && body.unit.is_none() {
        Place::Finished
    } else {
        return Err(ApiError::BadRequest(
            "an item played to its end keeps no place".to_string(),
        ));
    };
    blocking(move || {
        known(&node, &id)?;
        let at = Timestamp::from_unix(node.now(), 0)
            .map_err(|e| ApiError::Internal(format!("the node's clock: {e:?}")))?;
        let state = node
            .store()
            .set_place(&person_key(&person), &id, place, at, None)?;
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

/// `offset` and `limit` of a page, as the item lists take them.
#[derive(Debug, Default, serde::Deserialize)]
struct PlaysPage {
    offset: Option<usize>,
    limit: Option<usize>,
}

/// `GET /api/v1/plays`: how many sittings the person's log holds, and a page of them, the latest heard of first.
#[derive(Debug, ToValue)]
#[map(crate = ::areyto_api::guatiao)]
struct Plays {
    total: usize,
    plays: Vec<Played>,
}

/// A sitting as its person reads it.
#[derive(Debug, ToValue)]
#[map(crate = ::areyto_api::guatiao)]
struct Played {
    id: i64,
    item: String,
    #[map(rename = "ref")]
    reference: String,
    began: Timestamp,
    heard: Timestamp,
    position_ms: Option<u64>,
    unit: Option<u32>,
    finished: bool,
    target: Option<String>,
}

impl From<Play> for Played {
    fn from(play: Play) -> Played {
        Played {
            id: play.id,
            reference: item_ref(&play.item),
            item: play.item,
            began: play.began,
            heard: play.heard,
            position_ms: play.position_ms,
            unit: play.unit,
            finished: play.finished,
            target: play.target,
        }
    }
}

async fn plays(
    State(node): State<Shared>,
    person: Person,
    page: Result<Params<PlaysPage>, QueryRejection>,
) -> Answer {
    person.needs(rights::VIEW)?;
    let Params(page) = page?;
    blocking(move || {
        let (total, found) = node.store().plays(
            &person_key(&person),
            page.offset.unwrap_or(0),
            page.limit.unwrap_or(PAGE).min(PAGE),
        )?;
        Ok(answer(Plays {
            total,
            plays: found.into_iter().map(Played::from).collect(),
        }))
    })
    .await
}

async fn remove_play(State(node): State<Shared>, person: Person, Path(id): Path<String>) -> Answer {
    person.needs(rights::VIEW)?;
    let missing = || ApiError::NotFound(format!("play {id}"));
    let number: i64 = id.parse().map_err(|_| missing())?;
    let missing = missing();
    blocking(move || {
        if !node.store().remove_play(&person_key(&person), number)? {
            return Err(missing);
        }
        Ok(StatusCode::NO_CONTENT.into_response())
    })
    .await
}

async fn remove_plays(State(node): State<Shared>, person: Person) -> Answer {
    person.needs(rights::VIEW)?;
    blocking(move || {
        node.store().remove_plays(&person_key(&person))?;
        Ok(StatusCode::NO_CONTENT.into_response())
    })
    .await
}
