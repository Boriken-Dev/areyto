//! Providers' records read back: an item's record in each layer, the providers' own tables the catalog keeps, and
//! dropping one of those tables with every row and facet value it holds.

use areyto_api::guatiao::ToValue;
use areyto_api::models::Record;
use areyto_core::{RecordTable, Store as _};
use axum::http::StatusCode;
use axum::response::IntoResponse as _;

use super::{
    Answer, ApiError, Path, Person, Shared, State, answer, blocking, item_id, known, rights,
};

/// The routes, merged into the API's.
pub(super) fn routes() -> axum::Router<Shared> {
    use axum::routing::{delete, get};
    axum::Router::new()
        .route("/api/v1/items/{id}/records", get(item_records))
        .route("/api/v1/records", get(tables))
        .route("/api/v1/records/{table}", delete(drop_table))
}

/// `GET /api/v1/items/{id}/records`: the item's record as each layer wrote it, by layer.
#[derive(Debug, ToValue)]
#[map(crate = ::areyto_api::guatiao)]
struct ItemRecords {
    records: Vec<LayerRecord>,
}

/// One layer's record.
#[derive(Debug, ToValue)]
#[map(crate = ::areyto_api::guatiao)]
struct LayerRecord {
    layer: String,
    record: Record,
}

async fn item_records(
    State(node): State<Shared>,
    person: Person,
    Path(id): Path<String>,
) -> Answer {
    person.needs(rights::VIEW)?;
    let id = item_id(&id)?;
    blocking(move || {
        known(&node, &id)?;
        let records = node
            .store()
            .records(&id)?
            .into_iter()
            .map(|(layer, record)| LayerRecord { layer, record })
            .collect();
        Ok(answer(ItemRecords { records }))
    })
    .await
}

/// `GET /api/v1/records`: every provider table the catalog keeps, its provider loaded or not, by name.
#[derive(Debug, ToValue)]
#[map(crate = ::areyto_api::guatiao)]
struct Tables {
    tables: Vec<RecordTable>,
}

async fn tables(State(node): State<Shared>, person: Person) -> Answer {
    person.needs(rights::LIST)?;
    blocking(move || {
        let tables = crate::records::kept(&*node.store())?;
        Ok(answer(Tables { tables }))
    })
    .await
}

async fn drop_table(
    State(node): State<Shared>,
    person: Person,
    Path(named): Path<String>,
) -> Answer {
    person.needs(rights::MANAGE)?;
    blocking(
        move || match crate::records::drop(&mut *node.store(), &named)? {
            Some(_) => Ok(StatusCode::NO_CONTENT.into_response()),
            None => Err(ApiError::NotFound(format!("record table {named}"))),
        },
    )
    .await
}
