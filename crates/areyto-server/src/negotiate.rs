//! The formats the HTTP API speaks, in one place. A route answers a model ([`answer`]) and takes one ([`Model`]);
//! the model is rendered once, in the format the request's `Accept` chooses, and a body is read once, from the
//! format its `Content-Type` names. Guatiao's codecs do the work: guatiao-serde's for text, the catalog's
//! ([`areyto_core::wire`]) for the wire encoding.
//!
//! | Media type | Format |
//! | --- | --- |
//! | `application/json` | JSON: the default, for no `Accept`, `*/*` or `application/*`, and a body with no type |
//! | `application/vnd.guatiao.wire` | Guatiao's wire encoding, as the catalog keeps models |
//! | `application/yaml` | YAML |
//!
//! TOML is not offered: a TOML document is a table and has no null, and answers hold nulls and lists.

use alloc::sync::Arc;

use areyto_api::guatiao::{FromWalk, Walk};
use axum::body::{Body, Bytes};
use axum::extract::{FromRequest, OptionalFromRequest, Request};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use guatiao_serde::{Presentation, Walked, text};

use crate::error::{ApiError, Refusal};

extern crate alloc;

/// The most of a refusal's text body read to make it a model.
const REFUSAL: usize = 16 * 1024;

/// A format the API reads and writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    /// `application/json`.
    Json,
    /// `application/vnd.guatiao.wire`.
    Wire,
    /// `application/yaml`.
    Yaml,
}

impl Format {
    /// Every format, the default first.
    pub const ALL: [Format; 3] = [Format::Json, Format::Wire, Format::Yaml];

    /// Its media type.
    pub fn media_type(self) -> &'static str {
        match self {
            Format::Json => "application/json",
            Format::Wire => "application/vnd.guatiao.wire",
            Format::Yaml => "application/yaml",
        }
    }

    /// The format a media type names, its parameters ignored; `None` for one the API does not speak.
    pub fn named(media: &str) -> Option<Format> {
        let essence = media.split(';').next().unwrap_or_default().trim();
        Format::ALL
            .into_iter()
            .find(|f| f.media_type().eq_ignore_ascii_case(essence))
    }

    /// Every media type the API speaks, the default first.
    pub fn supported() -> Vec<String> {
        Format::ALL
            .iter()
            .map(|f| f.media_type().to_string())
            .collect()
    }

    /// `model` in this format. JSON goes through serde_json with the default presentation, so a number that is no
    /// 64-bit integer is written as the `f64` nearest it.
    ///
    /// # Errors
    ///
    /// Why the model has no form in it.
    pub fn render<T: Walk + ?Sized>(self, model: &T) -> Result<Vec<u8>, String> {
        let how = Presentation::new();
        match self {
            Format::Json => serde_json::to_vec(&Walked::new(model, how)).map_err(|e| e.to_string()),
            Format::Wire => areyto_core::wire::encode(model).map_err(|e| e.to_string()),
            Format::Yaml => text::yaml::to_string_of(model, how)
                .map(String::into_bytes)
                .map_err(|e| e.to_string()),
        }
    }

    /// The model `bytes` hold in this format.
    ///
    /// # Errors
    ///
    /// Why they are not a `T`.
    pub fn read<T: FromWalk>(self, bytes: &[u8]) -> Result<T, String> {
        let how = Presentation::new();
        let text = || core::str::from_utf8(bytes).map_err(|_| "the body is not UTF-8".to_string());
        match self {
            Format::Json => text::json::from_str_as(text()?, how).map_err(|e| e.to_string()),
            Format::Wire => areyto_core::wire::decode(bytes).map_err(|e| e.to_string()),
            Format::Yaml => text::yaml::from_str_as(text()?, how).map_err(|e| e.to_string()),
        }
    }
}

/// The format `headers`' `Accept` chooses: the one with the highest `q` (the first named among equals), `*/*` and
/// `application/*` being JSON; JSON with no `Accept`. `None` when it names only formats the API does not speak.
pub fn chosen(headers: &HeaderMap) -> Option<Format> {
    let mut ranges: Vec<(f32, Option<Format>)> = Vec::new();
    for value in headers.get_all(header::ACCEPT) {
        let Ok(value) = value.to_str() else {
            continue;
        };
        for range in value.split(',').filter(|r| !r.trim().is_empty()) {
            let mut pieces = range.split(';');
            let media = pieces.next().unwrap_or_default().trim();
            let q = pieces
                .filter_map(|p| p.trim().strip_prefix("q="))
                .find_map(|q| q.trim().parse::<f32>().ok())
                .unwrap_or(1.0);
            let format = if media == "*/*" || media.eq_ignore_ascii_case("application/*") {
                Some(Format::Json)
            } else {
                Format::named(media)
            };
            ranges.push((q, format));
        }
    }
    if ranges.is_empty() {
        return Some(Format::Json);
    }
    // Stable: among equal weights the first named wins.
    ranges.sort_by(|a, b| b.0.total_cmp(&a.0));
    ranges
        .into_iter()
        .filter(|(q, _)| *q > 0.0)
        .find_map(|(_, format)| format)
}

/// A model, rendered when the answer leaves.
trait Render: Send + Sync {
    fn render(&self, format: Format) -> Result<Vec<u8>, String>;
}

impl<T: Walk + Send + Sync> Render for T {
    fn render(&self, format: Format) -> Result<Vec<u8>, String> {
        format.render(self)
    }
}

/// The model an answer carries until [`render`] writes it.
#[derive(Clone)]
struct Pending(Arc<dyn Render>);

/// `model` as a `200` answer, in the format the request chooses.
pub fn answer<T: Walk + Send + Sync + 'static>(model: T) -> Response {
    answer_with(StatusCode::OK, model)
}

/// `model` as an answer with `status`, in the format the request chooses.
pub fn answer_with<T: Walk + Send + Sync + 'static>(status: StatusCode, model: T) -> Response {
    let mut response = status.into_response();
    response.extensions_mut().insert(Pending(Arc::new(model)));
    response
}

/// A request body read as `T` from the format its `Content-Type` names: JSON when it names none, `415` for a type
/// the API does not read, `400` for a body that is not a `T`. Taken as `Option<Model<T>>`, an empty body is `None`.
#[derive(Debug)]
pub struct Model<T>(pub T);

impl<S: Send + Sync, T: FromWalk> FromRequest<S> for Model<T> {
    type Rejection = ApiError;

    async fn from_request(request: Request, state: &S) -> Result<Self, ApiError> {
        let (format, bytes) = body_of(request, state).await?;
        format.read(&bytes).map(Model).map_err(ApiError::BadRequest)
    }
}

/// An empty body is no model: a route taking `Option<Model<T>>` uses its defaults then.
impl<S: Send + Sync, T: FromWalk> OptionalFromRequest<S> for Model<T> {
    type Rejection = ApiError;

    async fn from_request(request: Request, state: &S) -> Result<Option<Self>, ApiError> {
        let (format, bytes) = body_of(request, state).await?;
        if bytes.is_empty() {
            return Ok(None);
        }
        format
            .read(&bytes)
            .map(|model| Some(Model(model)))
            .map_err(ApiError::BadRequest)
    }
}

/// A request's body and the format its `Content-Type` names.
async fn body_of<S: Send + Sync>(request: Request, state: &S) -> Result<(Format, Bytes), ApiError> {
    let format = match request.headers().get(header::CONTENT_TYPE) {
        None => Format::Json,
        Some(named) => {
            let named = named.to_str().unwrap_or_default();
            Format::named(named).ok_or_else(|| ApiError::UnsupportedMediaType(named.to_string()))?
        }
    };
    let bytes = Bytes::from_request(request, state)
        .await
        .map_err(|e| ApiError::BadRequest(e.body_text()))?;
    Ok((format, bytes))
}

/// Refuses with `406`, before the route runs, a request whose `Accept` names no format the API writes: for the
/// routes that answer models, so nothing is done for an answer the client cannot read.
pub async fn acceptable(request: Request, next: Next) -> Response {
    if chosen(request.headers()).is_some() {
        next.run(request).await
    } else {
        ApiError::NotAcceptable.into_response()
    }
}

/// Renders the model an answer carries in the format the request chose, JSON when it chose none the API writes;
/// a refusal that carries none (axum's own: a wrong method, a body too large) becomes a [`Refusal`] first.
pub async fn render(request: Request, next: Next) -> Response {
    let format = chosen(request.headers()).unwrap_or(Format::Json);
    let response = next.run(request).await;
    let (mut parts, body) = response.into_parts();
    let model = match parts.extensions.remove::<Pending>() {
        Some(Pending(model)) => model,
        None if parts.status.is_client_error() || parts.status.is_server_error() => {
            let text = axum::body::to_bytes(body, REFUSAL)
                .await
                .map(|b| String::from_utf8_lossy(&b).trim().to_string())
                .unwrap_or_default();
            Arc::new(Refusal::of_status(parts.status, text))
        }
        None => return Response::from_parts(parts, body),
    };
    let (format, bytes) = match model.render(format) {
        Ok(bytes) => (format, bytes),
        Err(why) => {
            parts.status = StatusCode::INTERNAL_SERVER_ERROR;
            let refusal = Refusal::of(&ApiError::Internal(format!("the answer: {why}")));
            let bytes = Format::Json.render(&refusal).unwrap_or_default();
            (Format::Json, bytes)
        }
    };
    let headers = &mut parts.headers;
    headers.remove(header::CONTENT_LENGTH);
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static(format.media_type()),
    );
    headers.append(
        header::VARY,
        HeaderValue::from_static("Accept, Accept-Encoding"),
    );
    Response::from_parts(parts, Body::from(bytes))
}

/// The media types answers are compressed in when the client accepts it: the formats models are written in, and CSV.
/// Nothing else is: media, pictures and archives are packed already, a range is a slice of bytes as they are, and the
/// event stream is a WebSocket, which no answer body carries.
pub const COMPRESSED: [&str; 4] = [
    "application/json",
    "application/vnd.guatiao.wire",
    "application/yaml",
    "text/csv",
];

/// The fewest bytes an answer has before it is compressed: below it, the gzip header outweighs what it saves.
pub const SMALLEST_COMPRESSED: u64 = 256;

/// Which answers [`compression`] compresses: those of a type in [`COMPRESSED`] and at least [`SMALLEST_COMPRESSED`]
/// bytes long, when that is known.
#[derive(Debug, Clone, Copy, Default)]
pub struct Compressible;

impl tower_http::compression::Predicate for Compressible {
    fn should_compress<B: axum::body::HttpBody>(&self, response: &Response<B>) -> bool {
        let named = response
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default();
        let essence = named.split(';').next().unwrap_or_default().trim();
        let large = response
            .body()
            .size_hint()
            .exact()
            .is_none_or(|n| n >= SMALLEST_COMPRESSED);
        large && COMPRESSED.iter().any(|t| t.eq_ignore_ascii_case(essence))
    }
}

/// Compresses with gzip the answers [`Compressible`] takes, when the request's `Accept-Encoding` takes gzip; the
/// answer then says `Vary: Accept-Encoding`, as [`render`] says of every model it writes.
pub fn compression() -> tower_http::compression::CompressionLayer<Compressible> {
    tower_http::compression::CompressionLayer::new().compress_when(Compressible)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn accepting(value: &str) -> Option<Format> {
        let mut headers = HeaderMap::new();
        headers.insert(
            header::ACCEPT,
            HeaderValue::from_str(value).expect("a header"),
        );
        chosen(&headers)
    }

    #[test]
    fn accept_chooses_by_weight_then_order() {
        assert_eq!(chosen(&HeaderMap::new()), Some(Format::Json));
        assert_eq!(accepting("*/*"), Some(Format::Json));
        assert_eq!(accepting("application/*"), Some(Format::Json));
        assert_eq!(
            accepting("application/yaml, application/json"),
            Some(Format::Yaml)
        );
        assert_eq!(
            accepting("application/json;q=0.5, application/vnd.guatiao.wire"),
            Some(Format::Wire)
        );
        assert_eq!(
            accepting("text/html, application/yaml;q=0.1"),
            Some(Format::Yaml)
        );
        assert_eq!(accepting("application/yaml;q=0, text/html"), None);
        assert_eq!(accepting("text/html"), None);
        assert_eq!(
            accepting("Application/JSON; charset=utf-8"),
            Some(Format::Json)
        );
    }
}
