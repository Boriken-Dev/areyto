//! What a play session draws for a client: its rows (a `records` target's packets, lines, samples) and its pages (a
//! `pages` target's units, rendered). Each needs `play`; a session answers its owner and those holding `manage`.

use areyto_api::guatiao::{Bytes, ToValue, Value};

use super::{
    Answer, ApiError, PAGE, Params, Path, PathRejection, Person, QueryRejection, Shared, State,
    answer, blocking, rights,
};

/// The most pixels a page is rendered at: a session's page answer holds four bytes for each.
pub const MOST_PIXELS: u64 = 4096 * 4096;

/// The routes, merged into the API's.
pub(super) fn routes() -> axum::Router<Shared> {
    use axum::routing::{get, post};
    axum::Router::new()
        .route("/api/v1/sessions/{id}/rows", get(rows))
        .route("/api/v1/sessions/{id}/commands", post(command))
        .route("/api/v1/sessions/{id}/pages/{unit}", get(page))
}

/// `offset` (0 unless given) and `count` ([`PAGE`] unless given, and at most that).
#[derive(Debug, Default, serde::Deserialize)]
struct RowParams {
    offset: Option<u64>,
    count: Option<u32>,
}

/// `GET /api/v1/sessions/{id}/rows`: the rows from `offset`, as the target gave them; fewer than asked at the end.
#[derive(Debug, ToValue)]
#[map(crate = ::areyto_api::guatiao)]
struct Rows {
    offset: u64,
    rows: Vec<Value>,
}

/// The session `id` as `person` may use it, refused as not found when it is not theirs to see.
fn session_of<R>(
    node: &Shared,
    id: &str,
    person: &Person,
    use_it: impl FnOnce(&mut dyn areyto_api::PlaySession) -> Result<R, ApiError>,
) -> Result<R, ApiError> {
    let manages = person.rights.iter().any(|r| r == rights::MANAGE);
    node.with_session(id, &person.who.person, manages, use_it)
        .unwrap_or_else(|| Err(ApiError::NotFound(format!("session {id}"))))
}

async fn command(
    State(node): State<Shared>,
    person: Person,
    Path(id): Path<String>,
    body: Result<super::Model<areyto_api::kinds::play_target::Command>, ApiError>,
) -> Answer {
    person.needs(rights::PLAY)?;
    let super::Model(command) = body?;
    blocking(move || {
        session_of(&node, &id, &person, |session| {
            session.command(command).map_err(|e| {
                let why = super::scrub(&e.to_string());
                match e.status {
                    areyto_api::guatiao::Status::GUATIAO_ERR_BAD_VALUE => ApiError::BadRequest(why),
                    areyto_api::guatiao::Status::GUATIAO_ERR_UNSUPPORTED
                    | areyto_api::guatiao::Status::GUATIAO_ERR_REFUSED => ApiError::Conflict(why),
                    _ => ApiError::Provider(why),
                }
            })
        })?;
        Ok(axum::response::IntoResponse::into_response(
            axum::http::StatusCode::NO_CONTENT,
        ))
    })
    .await
}

async fn rows(
    State(node): State<Shared>,
    person: Person,
    Path(id): Path<String>,
    p: Result<Params<RowParams>, QueryRejection>,
) -> Answer {
    person.needs(rights::PLAY)?;
    let Params(p) = p?;
    let offset = p.offset.unwrap_or(0);
    let count = p
        .count
        .unwrap_or(u32::try_from(PAGE).unwrap_or(u32::MAX))
        .min(u32::try_from(PAGE).unwrap_or(u32::MAX));
    blocking(move || {
        let rows = session_of(&node, &id, &person, |session| {
            session
                .rows(offset, count)
                .map_err(|e| ApiError::Provider(super::scrub(&e.to_string())))
        })?;
        Ok(answer(Rows {
            offset,
            rows: rows.into_iter().collect(),
        }))
    })
    .await
}

/// `width` and `height`, in pixels.
#[derive(Debug, serde::Deserialize)]
struct PageParams {
    width: u32,
    height: u32,
}

/// `GET /api/v1/sessions/{id}/pages/{unit}`: the unit rendered at `width` by `height`, as rows of `bgrx` pixels, top
/// down.
#[derive(Debug, ToValue)]
#[map(crate = ::areyto_api::guatiao)]
struct Page {
    unit: u32,
    width: u32,
    height: u32,
    format: String,
    pixels: Bytes,
}

/// What a page's pixels are: blue, green, red and a byte unused, in rows from the top.
pub const PIXELS: &str = "bgrx";

async fn page(
    State(node): State<Shared>,
    person: Person,
    path: Result<Path<(String, u32)>, PathRejection>,
    p: Result<Params<PageParams>, QueryRejection>,
) -> Answer {
    person.needs(rights::PLAY)?;
    let Path((id, unit)) = path?;
    let Params(PageParams { width, height }) = p?;
    let pixels = u64::from(width) * u64::from(height);
    if pixels == 0 || pixels > MOST_PIXELS {
        return Err(ApiError::BadRequest(format!(
            "a page is 1 to {MOST_PIXELS} pixels, not {width} by {height}"
        )));
    }
    let size = usize::try_from(pixels * 4)
        .map_err(|_| ApiError::BadRequest(format!("{width} by {height} is too large here")))?;
    blocking(move || {
        let bytes = session_of(&node, &id, &person, |session| {
            let mut dst = vec![0_u8; size];
            let written = session
                .render_page(unit, width, height, &mut dst)
                .map_err(|e| ApiError::Provider(super::scrub(&e.to_string())))?;
            let written = usize::try_from(written).unwrap_or(0).min(size);
            dst.truncate(written);
            Ok(dst)
        })?;
        Ok(answer(Page {
            unit,
            width,
            height,
            format: PIXELS.to_string(),
            pixels: Bytes(bytes),
        }))
    })
    .await
}
