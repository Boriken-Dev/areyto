//! The browser's copy of a sign-in: a cookie no script reads, sent by the browser itself, so a page keeps no token and
//! an `<img>` or a `<video>` needs none in its URL.
//!
//! A browser sends it whoever wrote the page that asks, so it counts for less than a bearer: it is read only when no
//! `Authorization` came, and anything that changes something, or opens a WebSocket (which no other rule of the
//! browser's guards), must say it comes from a page of `[server] public_url`.

use core::time::Duration;

use axum::http::request::Parts;
use axum::http::{HeaderMap, HeaderValue, Method, header};

use super::ApiError;
use crate::node::Node;

/// The cookie's name: a browser takes a `__Host-` cookie only over TLS, for the whole of this host and no other.
pub(super) const NAME: &str = "__Host-areyto";
/// The cookie of a known device's mark, which a sign-in with a password from that browser presents again: its tries
/// count apart from a guesser's elsewhere. It signs nobody in.
pub(super) const DEVICE: &str = "__Host-areyto-device";

/// `Set-Cookie` for `token`, lasting `lasts`; none at all makes the browser forget it.
pub(super) fn set(token: &str, lasts: Duration) -> Result<HeaderValue, ApiError> {
    set_named(NAME, token, lasts)
}

/// `Set-Cookie` for a known device's `mark`, lasting `lasts`.
pub(super) fn set_device(mark: &str, lasts: Duration) -> Result<HeaderValue, ApiError> {
    set_named(DEVICE, mark, lasts)
}

/// The known device's mark the browser sent, when it sent one.
pub(super) fn device(headers: &HeaderMap) -> Option<&str> {
    held_named(headers, DEVICE)
}

fn set_named(name: &str, value: &str, lasts: Duration) -> Result<HeaderValue, ApiError> {
    let text = format!(
        "{name}={value}; Max-Age={}; Path=/; Secure; HttpOnly; SameSite=Strict",
        lasts.as_secs()
    );
    let mut value = HeaderValue::from_str(&text).map_err(|e| ApiError::Internal(e.to_string()))?;
    value.set_sensitive(true);
    Ok(value)
}

/// The cookie's token, from a request that may use it.
pub(super) fn token(parts: &Parts, node: &Node) -> Result<String, ApiError> {
    let token = held(&parts.headers).ok_or(ApiError::Unauthorized)?;
    let only_reads = matches!(parts.method, Method::GET | Method::HEAD | Method::OPTIONS)
        && !parts.headers.contains_key(header::UPGRADE);
    if !only_reads {
        from_own_page(node, &parts.headers)?;
    }
    Ok(token.to_owned())
}

/// The value of the one sign-in cookie; with two, one of them is somebody else's.
fn held(headers: &HeaderMap) -> Option<&str> {
    held_named(headers, NAME)
}

/// The value of the one cookie named `wanted`.
fn held_named<'a>(headers: &'a HeaderMap, wanted: &str) -> Option<&'a str> {
    let mut values = headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(';'))
        .filter_map(|pair| pair.trim().split_once('='))
        .filter(|(name, _)| *name == wanted)
        .map(|(_, value)| value);
    let value = values.next()?;
    values.next().is_none().then_some(value)
}

/// Refuses a request whose `Origin` is not `[server] public_url`'s, or that has none, or any while no URL is set.
pub(super) fn from_own_page(node: &Node, headers: &HeaderMap) -> Result<(), ApiError> {
    let mut origins = headers.get_all(header::ORIGIN).iter();
    match (origins.next(), origins.next(), node.public_origin()) {
        (Some(origin), None, Some(own)) if origin.as_bytes() == own.as_bytes() => Ok(()),
        _ => Err(ApiError::ForeignOrigin),
    }
}
