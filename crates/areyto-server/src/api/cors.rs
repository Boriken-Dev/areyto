//! Cross-origin byte reads by holders of a ticket.

use axum::extract::{Request, State};
use axum::http::{HeaderValue, Method, StatusCode, Uri, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};

use super::{ApiError, Params, Shared, TicketParam, artwork, item_id, may_read, outputs};

fn grant(uri: &Uri) -> Option<(String, String)> {
    let path = uri.path().strip_prefix("/api/v1/items/")?;
    let mut fields = path.split('/');
    let item = item_id(fields.next()?).ok()?;
    let route = fields.next()?;
    let subject = match (route, fields.next()) {
        ("tickets", Some(token)) if fields.next() == Some("files") => {
            return Some((item, token.to_string()));
        }
        ("content", Some(token)) => {
            return outputs::named_grant(&item, token, fields.next()?, fields.next()?);
        }
        ("artwork", Some(role)) => artwork::ticket_scope(&item, role),
        ("stream" | "units" | "content", _) => item,
        _ => return None,
    };
    let Params(query) = Params::<TicketParam>::try_from_uri(uri).ok()?;
    Some((subject, query.ticket?))
}

pub(super) async fn bytes(State(node): State<Shared>, request: Request, next: Next) -> Response {
    let method = request.method();
    let preflight = *method == Method::OPTIONS;
    if !preflight && *method != Method::GET && *method != Method::HEAD {
        return next.run(request).await;
    }
    let Some((scope, token)) = grant(request.uri()) else {
        return if preflight {
            StatusCode::METHOD_NOT_ALLOWED.into_response()
        } else {
            next.run(request).await
        };
    };
    // A route given a ticket is opened by that alone, and checks it; a preflight enters none.
    let mut response = if preflight {
        match may_read(&node, &scope, Some(&token), Err(ApiError::Unauthorized)).await {
            Ok(()) => StatusCode::NO_CONTENT.into_response(),
            Err(why) => return why.into_response(),
        }
    } else {
        next.run(request).await
    };
    if response.status() == StatusCode::UNAUTHORIZED {
        return response;
    }
    let headers = response.headers_mut();
    headers.insert(
        header::ACCESS_CONTROL_ALLOW_ORIGIN,
        HeaderValue::from_static("*"),
    );
    headers.insert(
        header::ACCESS_CONTROL_EXPOSE_HEADERS,
        HeaderValue::from_static("Content-Range, Content-Length, Accept-Ranges"),
    );
    if preflight {
        headers.insert(
            header::ACCESS_CONTROL_ALLOW_METHODS,
            HeaderValue::from_static("GET, HEAD, OPTIONS"),
        );
        headers.insert(
            header::ACCESS_CONTROL_ALLOW_HEADERS,
            HeaderValue::from_static("Range, If-Range, If-None-Match"),
        );
    }
    response
}

pub(super) async fn preflight() -> StatusCode {
    // The ticket middleware issues preflight answers.
    StatusCode::METHOD_NOT_ALLOWED
}
