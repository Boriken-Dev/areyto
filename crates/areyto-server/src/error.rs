//! What the API answers when it refuses: a status and `{"error": "<why>"}`.

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};

/// A refusal or a failure, as the API answers it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ApiError {
    /// 400: the request is wrong; says what.
    BadRequest(String),
    /// 401: no key or ticket, or one not known.
    Unauthorized,
    /// 403: the person lacks the right named.
    Forbidden(String),
    /// 404: nothing by that name.
    NotFound(String),
    /// 409: it would break something that depends on it.
    Conflict(String),
    /// 502: a provider failed.
    Provider(String),
    /// 500: the node failed.
    Internal(String),
}

impl core::fmt::Display for ApiError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::BadRequest(m) | Self::Conflict(m) | Self::Provider(m) | Self::Internal(m) => {
                f.write_str(m)
            }
            Self::Unauthorized => f.write_str("a key or a ticket is needed"),
            Self::Forbidden(right) => write!(f, "needs the right `{right}`"),
            Self::NotFound(what) => write!(f, "no {what}"),
        }
    }
}

impl core::error::Error for ApiError {}

impl ApiError {
    /// The status it answers with.
    pub fn status(&self) -> StatusCode {
        match self {
            Self::BadRequest(_) => StatusCode::BAD_REQUEST,
            Self::Unauthorized => StatusCode::UNAUTHORIZED,
            Self::Forbidden(_) => StatusCode::FORBIDDEN,
            Self::NotFound(_) => StatusCode::NOT_FOUND,
            Self::Conflict(_) => StatusCode::CONFLICT,
            Self::Provider(_) => StatusCode::BAD_GATEWAY,
            Self::Internal(_) => StatusCode::INTERNAL_SERVER_ERROR,
        }
    }
}

impl From<areyto_core::Error> for ApiError {
    fn from(e: areyto_core::Error) -> Self {
        use areyto_core::Error;
        match e {
            Error::Invalid(m) => Self::BadRequest(m),
            Error::NotFound(m) => Self::NotFound(m),
            Error::Provider(m) => Self::Provider(m),
            other => Self::Internal(other.to_string()),
        }
    }
}

impl ApiError {
    /// The stable code a client matches on: `bad_request`, `unauthorized`, `forbidden`,
    /// `not_found`, `conflict`, `provider_failed` or `internal`.
    pub fn code(&self) -> &'static str {
        match self {
            Self::BadRequest(_) => "bad_request",
            Self::Unauthorized => "unauthorized",
            Self::Forbidden(_) => "forbidden",
            Self::NotFound(_) => "not_found",
            Self::Conflict(_) => "conflict",
            Self::Provider(_) => "provider_failed",
            Self::Internal(_) => "internal",
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let mut body = serde_json::json!({ "error": self.to_string(), "code": self.code() });
        if let Self::Forbidden(right) = &self {
            body["right"] = serde_json::Value::String(right.clone());
        }
        let mut response = (self.status(), Json(body)).into_response();
        if self == Self::Unauthorized {
            response.headers_mut().insert(
                axum::http::header::WWW_AUTHENTICATE,
                axum::http::HeaderValue::from_static("Bearer"),
            );
        }
        response
    }
}
