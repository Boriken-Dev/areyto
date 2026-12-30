//! An item's units and a publication's members, for a browser: a page as a picture an `<img>` draws, a book's
//! section as a document a frame shows, with the styles, fonts and pictures its relative links name.
//!
//! A frame and an `<img>` send no `Authorization`: each route takes the sign-in cookie, a bearer, or the item's
//! ticket. A ticket rides in a member's path (`tickets/{ticket}/files/...`), not its query, so the relative links of
//! a section it opened carry it too. Every answer is under [`POLICY`]: nothing it holds runs a script.

use core::hash::{Hash as _, Hasher as _};

use areyto_api::kinds::content_type::{Unit, UnitAsk};
use areyto_api::shape::{layout, structure};
use areyto_core::Item;
use areyto_core::play;
use axum::body::Body;
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};

use super::{
    Answer, ApiError, Asked, Params, Path, PathRejection, QueryRejection, Shared, State, blocking,
    escape, item_id, item_ref, known, may_read,
};

/// What a unit or a member may do in the browser: draw itself, its own pictures, styles and fonts, and nothing else.
/// `sandbox` without `allow-scripts` runs no script, inline or not, whatever the document holds.
pub const POLICY: &str = "sandbox allow-same-origin; default-src 'none'; img-src 'self' data:; \
    style-src 'self' 'unsafe-inline'; font-src 'self' data:";

/// How long a browser may keep a unit before it asks again with its validator.
pub const KEEP: &str = "private, max-age=3600";

/// The longest member path the routes take, in bytes.
pub const MAX_PATH: usize = 1024;

/// The picture formats every browser draws, taken after those its `Accept` names.
pub const DRAWN: [&str; 4] = ["image/jpeg", "image/png", "image/webp", "image/gif"];

/// The routes, outside the model negotiation: they answer bytes.
pub(super) fn routes() -> axum::Router<Shared> {
    use axum::routing::get;
    axum::Router::new()
        .route(
            "/api/v1/items/{id}/units/{n}",
            get(unit).options(super::cors::preflight),
        )
        .route("/api/v1/items/{id}/files/{*path}", get(file))
        .route(
            "/api/v1/items/{id}/tickets/{ticket}/files/{*path}",
            get(ticketed_file).options(super::cors::preflight),
        )
}

/// `edge`: the most pixels on a picture's longer side; `format`: the one picture format to answer in, over what
/// `Accept` names; `ticket`: the item's ticket, when no cookie or bearer comes.
#[derive(Debug, Default, serde::Deserialize)]
struct UnitParams {
    edge: Option<u32>,
    format: Option<String>,
    ticket: Option<String>,
}

/// The picture formats a request's `Accept` names, in its order, then [`DRAWN`].
fn takes(headers: &HeaderMap) -> Vec<String> {
    let mut takes: Vec<String> = headers
        .get_all(header::ACCEPT)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(','))
        .filter_map(|range| range.split(';').next())
        .map(|t| t.trim().to_ascii_lowercase())
        .filter(|t| t.starts_with("image/") && t != "image/*")
        .collect();
    for drawn in DRAWN {
        if !takes.iter().any(|t| t == drawn) {
            takes.push(drawn.to_string());
        }
    }
    takes
}

/// Whether `path` names a member as an archive does: relative, no `.` or `..` step, no backslash, at most
/// [`MAX_PATH`] bytes.
pub fn plain_path(path: &str) -> bool {
    !path.is_empty()
        && path.len() <= MAX_PATH
        && !path.starts_with('/')
        && !path.contains(['\\', '\0'])
        && path
            .split('/')
            .all(|step| !step.is_empty() && step != "." && step != "..")
}

/// The validator of what `item` answers for `what`: it changes when the item's bytes do.
fn validator(item: &Item, what: &str) -> String {
    let mut hasher = std::hash::DefaultHasher::new();
    item.id.hash(&mut hasher);
    item.source.as_ref().map(|s| &s.stamp).hash(&mut hasher);
    item.hash.hash(&mut hasher);
    what.hash(&mut hasher);
    format!("\"{:016x}\"", hasher.finish())
}

/// Whether the request already holds `etag`.
pub(super) fn fresh(headers: &HeaderMap, etag: &str) -> bool {
    headers
        .get_all(header::IF_NONE_MATCH)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(','))
        .any(|tag| {
            let tag = tag.trim();
            tag == "*" || tag.trim_start_matches("W/") == etag
        })
}

fn header_value(text: &str) -> Result<HeaderValue, ApiError> {
    HeaderValue::from_str(text).map_err(|e| ApiError::Internal(e.to_string()))
}

/// The headers every unit and member answer carries.
fn guard(response: &mut Response, etag: &str) -> Result<(), ApiError> {
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(POLICY),
    );
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static(KEEP));
    headers.insert(header::ETAG, header_value(etag)?);
    headers.insert(header::VARY, HeaderValue::from_static("Accept, Cookie"));
    Ok(())
}

fn not_modified(etag: &str) -> Answer {
    let mut response = StatusCode::NOT_MODIFIED.into_response();
    guard(&mut response, etag)?;
    Ok(response)
}

fn bytes_of(unit: Unit, etag: &str) -> Answer {
    let mut response = Response::new(Body::from(unit.bytes.as_ref().to_vec()));
    response
        .headers_mut()
        .insert(header::CONTENT_TYPE, header_value(&unit.format)?);
    guard(&mut response, etag)?;
    Ok(response)
}

/// The unit `ask` names of `item`: the store is asked for its bytes only, and the unit made in a turn of its own.
fn drawn(node: &super::Node, item: &Item, ask: UnitAsk) -> Result<Unit, ApiError> {
    let built = node.built();
    let stream = play::bytes(&*node.store(), built.providers(), item)?;
    let _turn = node.drawing().turn();
    Ok(play::unit(built.providers(), item, stream, ask)?)
}

/// The path of member `path` of `id`, with `ticket` in it when one opened it.
fn member_path(id: &str, ticket: Option<&str>, path: &str) -> String {
    let steps: Vec<String> = path.split('/').map(escape).collect();
    match ticket {
        Some(ticket) => format!(
            "/api/v1/items/{}/tickets/{}/files/{}",
            item_ref(id),
            escape(ticket),
            steps.join("/")
        ),
        None => format!("/api/v1/items/{}/files/{}", item_ref(id), steps.join("/")),
    }
}

fn reflowable(item: &Item) -> bool {
    item.shape.structure == structure::SEQUENCE
        && item
            .shape
            .sequence
            .as_ref()
            .is_some_and(|s| s.layout == layout::REFLOWABLE)
}

/// `GET /api/v1/items/{id}/units/{n}?edge=N&format=F`: unit `n` from 0. A picture (a page, a photograph) as it is
/// when the browser draws its format and no `edge` is asked, else fitted to `edge` in a format its `Accept` (or
/// `format`) names; a section
/// of a reflowable item redirects (303) to its member, whose relative links then work.
async fn unit(
    State(node): State<Shared>,
    path: Result<Path<(String, u32)>, PathRejection>,
    params: Result<Params<UnitParams>, QueryRejection>,
    asked: Result<Asked, ApiError>,
    headers: HeaderMap,
) -> Answer {
    let Path((id, n)) = path?;
    let Params(params) = params?;
    let id = item_id(&id)?;
    may_read(&node, &id, params.ticket.as_deref(), asked).await?;
    let takes = match &params.format {
        Some(format) => vec![format.clone()],
        None => takes(&headers),
    };
    let ask = UnitAsk {
        index: n,
        path: None,
        edge: params.edge,
        takes: takes.clone(),
    };
    let item = {
        let (node, id) = (node.clone(), id.clone());
        blocking(move || known(&node, &id)).await?
    };
    if reflowable(&item) {
        let unit = {
            let node = node.clone();
            let item = item.clone();
            blocking(move || drawn(&node, &item, ask)).await?
        };
        let member = unit
            .path
            .ok_or_else(|| ApiError::Provider(format!("section {n} names no member")))?;
        let mut response = StatusCode::SEE_OTHER.into_response();
        response.headers_mut().insert(
            header::LOCATION,
            header_value(&member_path(&id, params.ticket.as_deref(), &member))?,
        );
        response.headers_mut().insert(
            header::CACHE_CONTROL,
            HeaderValue::from_static("private, no-store"),
        );
        return Ok(response);
    }
    let etag = validator(
        &item,
        &format!("unit {n} edge {:?} takes {}", params.edge, takes.join(",")),
    );
    if fresh(&headers, &etag) {
        return not_modified(&etag);
    }
    let unit = blocking(move || drawn(&node, &item, ask)).await?;
    bytes_of(unit, &etag)
}

async fn member(
    node: Shared,
    id: String,
    ticket: Option<String>,
    path: String,
    asked: Result<Asked, ApiError>,
    headers: HeaderMap,
) -> Answer {
    let id = item_id(&id)?;
    may_read(&node, &id, ticket.as_deref(), asked).await?;
    if !plain_path(&path) {
        return Err(ApiError::BadRequest(format!(
            "a member path is relative, without '.' or '..' steps, and at most {MAX_PATH} bytes"
        )));
    }
    let item = {
        let (node, id) = (node.clone(), id.clone());
        blocking(move || known(&node, &id)).await?
    };
    let etag = validator(&item, &format!("member {path}"));
    if fresh(&headers, &etag) {
        return not_modified(&etag);
    }
    let ask = UnitAsk {
        path: Some(path),
        ..UnitAsk::default()
    };
    let unit = blocking(move || drawn(&node, &item, ask)).await?;
    bytes_of(unit, &etag)
}

/// `GET /api/v1/items/{id}/files/{path}`: a member of a publication its manifest lists (a section, a style, a font,
/// a picture), with its own type; by the cookie or a bearer.
async fn file(
    State(node): State<Shared>,
    path: Result<Path<(String, String)>, PathRejection>,
    asked: Result<Asked, ApiError>,
    headers: HeaderMap,
) -> Answer {
    let Path((id, path)) = path?;
    member(node, id, None, path, asked, headers).await
}

/// `GET /api/v1/items/{id}/tickets/{ticket}/files/{path}`: [`file`] by the item's ticket.
async fn ticketed_file(
    State(node): State<Shared>,
    path: Result<Path<(String, String, String)>, PathRejection>,
    asked: Result<Asked, ApiError>,
    headers: HeaderMap,
) -> Answer {
    let Path((id, ticket, path)) = path?;
    member(node, id, Some(ticket), path, asked, headers).await
}

#[cfg(test)]
mod tests {
    use super::{MAX_PATH, plain_path};

    #[test]
    fn a_member_path_is_relative_and_never_steps_out() {
        assert!(plain_path("OEBPS/Text/one.xhtml"));
        for path in [
            "",
            "/OEBPS/one.xhtml",
            "OEBPS/../secret",
            "..",
            "OEBPS/./one.xhtml",
            "OEBPS//one.xhtml",
            "OEBPS\\one.xhtml",
            "OEBPS/one\0.xhtml",
        ] {
            assert!(!plain_path(path), "{path:?}");
        }
        assert!(!plain_path(&"a".repeat(MAX_PATH + 1)));
    }
}
