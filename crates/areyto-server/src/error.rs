//! What the API answers when it refuses: a status and a [`Refusal`], `{"error": "<why>", "code": "<code>"}` in
//! JSON, in the format the request chose like any answer. The routes a person signs in by answer the same status with
//! a model of their own (`crate::api::sign_in`).

use areyto_api::guatiao::ToValue;
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};

use crate::negotiate::{Format, answer_with};

/// A refusal or a failure, as the API answers it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ApiError {
    /// 400: the request is wrong; says what.
    BadRequest(String),
    /// 401: no key or ticket, or one not known.
    Unauthorized,
    /// 401: no client certificate came with the request, or one that cannot be read.
    NoCertificate,
    /// 401: the client certificate is pinned to no account that may sign in with it.
    Unpinned,
    /// 401: the client certificate is outside its dates.
    Expired,
    /// 403: the sign-in method named is not offered to the caller.
    NotOffered(String),
    /// 403: a request authorized by the cookie came from a page of another site, or one that does not say.
    ForeignOrigin,
    /// 429: the caller failed to sign in too often. The argument is the seconds to wait, `None` where telling them
    /// would tell when other people tried; a sign-in's own answer says it and no other does.
    TooManyTries(Option<u64>),
    /// 403: the person lacks the right named.
    Forbidden(String),
    /// 404: nothing by that name.
    NotFound(String),
    /// 406: `Accept` names no format the API writes.
    NotAcceptable,
    /// 409: it would break something that depends on it.
    Conflict(String),
    /// 415: the body is in a format the API does not read, the media type named.
    UnsupportedMediaType(String),
    /// 502: a provider failed.
    Provider(String),
    /// 503: every making place is occupied. The argument is the number of seconds before retrying.
    Busy(u64),
    /// 503: what the answer depends on could not be found out (the accounts could not be read); try again later.
    Unavailable(String),
    /// 500: the node failed.
    Internal(String),
}

impl core::fmt::Display for ApiError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::BadRequest(m)
            | Self::Conflict(m)
            | Self::Provider(m)
            | Self::Unavailable(m)
            | Self::Internal(m) => f.write_str(m),
            Self::Unauthorized => f.write_str("a key or a ticket is needed"),
            Self::Busy(_) => f.write_str("the node has no place free for this"),
            Self::NoCertificate => f.write_str("no client certificate came with the request"),
            Self::Unpinned => {
                f.write_str("the client certificate is not one an account has pinned")
            }
            Self::Expired => f.write_str("the client certificate is outside its dates"),
            Self::NotOffered(method) => {
                write!(f, "signing in with a {method} is not offered from here")
            }
            Self::ForeignOrigin => {
                f.write_str("the request's `Origin` is not `[server] public_url`'s")
            }
            Self::TooManyTries(_) => f.write_str("too many tries; wait a while"),
            Self::Forbidden(right) => write!(f, "needs the right `{right}`"),
            Self::NotFound(what) => write!(f, "no {what}"),
            Self::NotAcceptable => write!(
                f,
                "`Accept` names no format the API writes; it writes {}",
                Format::supported().join(", ")
            ),
            Self::UnsupportedMediaType(media) => write!(
                f,
                "a body in `{media}` is not read; the API reads {}",
                Format::supported().join(", ")
            ),
        }
    }
}

impl core::error::Error for ApiError {}

impl ApiError {
    /// The status it answers with.
    pub fn status(&self) -> StatusCode {
        match self {
            Self::BadRequest(_) => StatusCode::BAD_REQUEST,
            Self::Unauthorized | Self::NoCertificate | Self::Unpinned | Self::Expired => {
                StatusCode::UNAUTHORIZED
            }
            Self::Forbidden(_) | Self::NotOffered(_) | Self::ForeignOrigin => StatusCode::FORBIDDEN,
            Self::TooManyTries(_) => StatusCode::TOO_MANY_REQUESTS,
            Self::NotFound(_) => StatusCode::NOT_FOUND,
            Self::NotAcceptable => StatusCode::NOT_ACCEPTABLE,
            Self::Conflict(_) => StatusCode::CONFLICT,
            Self::UnsupportedMediaType(_) => StatusCode::UNSUPPORTED_MEDIA_TYPE,
            Self::Provider(_) => StatusCode::BAD_GATEWAY,
            Self::Unavailable(_) | Self::Busy(_) => StatusCode::SERVICE_UNAVAILABLE,
            Self::Internal(_) => StatusCode::INTERNAL_SERVER_ERROR,
        }
    }

    /// The stable code a client matches on: `bad_request`, `unauthorized`, `forbidden`, `not_found`,
    /// `not_acceptable`, `conflict`, `unsupported_media_type`, `provider_failed`, `unavailable` or `internal`; and of
    /// signing in `no_certificate`, `unpinned`, `expired`, `not_offered`, `too_many_tries` or `foreign_origin`.
    pub fn code(&self) -> &'static str {
        match self {
            Self::BadRequest(_) => "bad_request",
            Self::Unauthorized => "unauthorized",
            Self::NoCertificate => "no_certificate",
            Self::Unpinned => "unpinned",
            Self::Expired => "expired",
            Self::NotOffered(_) => "not_offered",
            Self::ForeignOrigin => "foreign_origin",
            Self::TooManyTries(_) => "too_many_tries",
            Self::Forbidden(_) => "forbidden",
            Self::NotFound(_) => "not_found",
            Self::NotAcceptable => "not_acceptable",
            Self::Conflict(_) => "conflict",
            Self::UnsupportedMediaType(_) => "unsupported_media_type",
            Self::Provider(_) => "provider_failed",
            Self::Busy(_) => "busy",
            Self::Unavailable(_) => "unavailable",
            Self::Internal(_) => "internal",
        }
    }

    /// Sets the headers it answers with, whatever model says it: how to authenticate, and when to come back.
    pub(crate) fn head(&self, headers: &mut HeaderMap) {
        if *self == Self::Unauthorized {
            headers.insert(header::WWW_AUTHENTICATE, HeaderValue::from_static("Bearer"));
        }
        if let Self::Busy(seconds) = self {
            headers.insert(header::RETRY_AFTER, HeaderValue::from(*seconds));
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

/// A refusal as the API answers it.
#[derive(Debug, Clone, PartialEq, Eq, ToValue)]
#[map(crate = ::areyto_api::guatiao)]
pub struct Refusal {
    /// Why, in words.
    pub error: String,
    /// What a client matches on ([`ApiError::code`]).
    pub code: String,
    /// For `forbidden`, the right lacking.
    pub right: Option<String>,
    /// For `not_acceptable` and `unsupported_media_type`, the media types the API speaks.
    pub supported: Option<Vec<String>>,
}

impl Refusal {
    /// `error` as answered.
    pub fn of(error: &ApiError) -> Refusal {
        Refusal {
            error: error.to_string(),
            code: error.code().to_string(),
            right: match error {
                ApiError::Forbidden(right) => Some(right.clone()),
                _ => None,
            },
            supported: matches!(
                error,
                ApiError::NotAcceptable | ApiError::UnsupportedMediaType(_)
            )
            .then(Format::supported),
        }
    }

    /// A refusal with `status` that no route made (a wrong method, a body too large), saying `text`, or the status's
    /// reason when it says nothing.
    pub fn of_status(status: StatusCode, text: String) -> Refusal {
        let error = if text.is_empty() {
            status
                .canonical_reason()
                .unwrap_or("refused")
                .to_lowercase()
        } else {
            text
        };
        let code = match status.as_u16() {
            401 => "unauthorized",
            403 => "forbidden",
            404 => "not_found",
            405 => "method_not_allowed",
            406 => "not_acceptable",
            409 => "conflict",
            413 => "too_large",
            415 => "unsupported_media_type",
            416 => "range_not_satisfiable",
            429 => "too_many_tries",
            502 => "provider_failed",
            500..=599 => "internal",
            _ => "bad_request",
        };
        Refusal {
            error,
            code: code.to_string(),
            right: None,
            supported: None,
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let mut response = answer_with(self.status(), Refusal::of(&self));
        self.head(response.headers_mut());
        response
    }
}
