//! Who is asking: the account a request's key, sign-in token or cookie names, its rights, what it was proved with and
//! how long a sign-in has left. A page asks it first, to know whether the browser's cookie still signs it in, and the
//! answer renews the cookie, so it never ends before its sign-in does.
//!
//! Where the account is signed in: each of its sign-ins, listed, and ended one by one.

use core::time::Duration;

use areyto_api::guatiao::ToValue;
use axum::extract::Path;
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::IntoResponse as _;

use super::{Answer, ApiError, Asked, Person, Shared, State, answer, blocking, cookie, identified};
use crate::node::{Node, Proof, SignIn};
use crate::signins::Made;

/// The routes, merged into the API's.
pub(super) fn routes() -> axum::Router<Shared> {
    use axum::routing::{delete, get};
    axum::Router::new()
        .route("/api/v1/account", get(asking))
        .route("/api/v1/account/sessions", get(sessions))
        .route("/api/v1/account/sessions/{id}", delete(end))
}

/// How a key proved who it is: no sign-in, it lasts until it is removed.
const KEY: &str = "key";

/// `GET /api/v1/account`.
#[derive(Debug, ToValue)]
#[map(crate = ::areyto_api::guatiao)]
struct Asking {
    /// The account's name.
    name: String,
    /// Every right it holds.
    rights: Vec<String>,
    /// `password` or `certificate`, what the sign-in was made with; `key` for a key.
    by: String,
    /// The seconds the sign-in has left from now unless used again; none for a key.
    seconds: Option<u64>,
}

async fn asking(State(node): State<Shared>, asked: Asked) -> Answer {
    blocking(move || {
        let (person, signed, cookie) = renewed(&node, &asked)?;
        let by = signed.as_ref().map_or(KEY, |signed| signed.proof.method());
        let response = answer(Asking {
            name: person.who.name,
            rights: person.rights,
            by: by.to_owned(),
            seconds: signed.map(|signed| signed.left.as_secs()),
        });
        Ok(match cookie {
            Some(set) => with_cookie(response, set),
            None => response,
        })
    })
    .await
}

/// Who `asked` is, and the sign-in it carries (none for a key), as [`identified`]. One that came in the browser's cookie
/// comes with that cookie to set again, for as long as the sign-in now lasts: whoever tells a page how long that is
/// sends it, so the cookie never ends first.
pub(super) fn renewed(
    node: &Node,
    asked: &Asked,
) -> Result<(Person, Option<SignIn>, Option<HeaderValue>), ApiError> {
    let (person, signed) = identified(node, asked)?;
    let Some(signed) = signed else {
        return Ok((person, None, None));
    };
    if !asked.cookie {
        return Ok((person, Some(signed), None));
    }
    let (signed, set) = if signed.session.is_some() {
        let set = cookie::set(&asked.token, signed.left)?;
        (signed, set)
    } else {
        let (token, made) = taken_once(node, asked, &person.who, &signed)?;
        let set = cookie::set(&token, made.left)?;
        (made, set)
    };
    Ok((person, Some(signed), Some(set)))
}

pub(super) fn with_cookie(
    mut response: axum::response::Response,
    set: HeaderValue,
) -> axum::response::Response {
    response.headers_mut().insert(header::SET_COOKIE, set);
    response
}

/// A browser's cookie of a sign-in made before sessions, taken once: a session in its place, of the same account by the
/// same proof, and the old ticket revoked. A certificate's lasts no longer than the old one would have, which lasted no
/// longer than the certificate. This goes when [`Node::legacy_sign_in`] does.
fn taken_once(
    node: &Node,
    asked: &Asked,
    who: &crate::access::Who,
    signed: &SignIn,
) -> Result<(String, SignIn), ApiError> {
    let certificate_until = match signed.proof {
        Proof::Certificate(_) => signed.until,
        Proof::Password => None,
    };
    let made = node.sign_ins.make(&Made {
        who,
        proof: &signed.proof,
        certificate_until,
        page: true,
        agent: asked.agent.as_deref(),
        from: asked.caller.address.map(|address| address.to_string()),
    })?;
    node.revoke_ticket(&asked.token);
    Ok(made)
}

/// `GET /api/v1/account/sessions`.
#[derive(Debug, ToValue)]
#[map(crate = ::areyto_api::guatiao)]
struct Sessions {
    /// The account's sign-ins, the one used last first.
    sessions: Vec<Shown>,
}

/// One sign-in of the account.
#[derive(Debug, ToValue)]
#[map(crate = ::areyto_api::guatiao)]
struct Shown {
    /// What ends it: never its token, nor anything a token is made from.
    id: String,
    /// What it is, in a few plain words ("Chrome on Windows").
    device: String,
    /// The address it was made from.
    made_from: Option<String>,
    /// The address it was last used from.
    used_from: Option<String>,
    /// When it was made, in seconds since the Unix epoch.
    made_unix: i64,
    /// When it was last used.
    used_unix: i64,
    /// `password` or `certificate`.
    by: String,
    /// When it ends unless used again.
    ends_unix: Option<i64>,
    /// Whether it is the one this request came with.
    current: bool,
}

async fn sessions(State(node): State<Shared>, asked: Asked) -> Answer {
    blocking(move || {
        let (person, signed) = identified(&node, &asked)?;
        let current = signed.and_then(|signed| signed.session);
        let listed = node.sign_ins.list(&person.who.person)?;
        Ok(answer(Sessions {
            sessions: listed
                .into_iter()
                .map(|listed| Shown {
                    current: current.as_deref() == Some(listed.id.as_str()),
                    id: listed.id,
                    device: listed.device,
                    made_from: listed.made_from,
                    used_from: listed.used_from,
                    made_unix: listed.made_unix,
                    used_unix: listed.used_unix,
                    by: listed.by,
                    ends_unix: listed.ends_unix,
                })
                .collect(),
        }))
    })
    .await
}

/// `DELETE /api/v1/account/sessions/{id}`: one of the account's own sign-ins, this one included; another's is none.
async fn end(State(node): State<Shared>, asked: Asked, Path(id): Path<String>) -> Answer {
    blocking(move || {
        let (person, signed) = identified(&node, &asked)?;
        if !node.sign_ins.end_id(&person.who.person, &id)? {
            return Err(ApiError::NotFound(format!("sign-in {id}")));
        }
        let this = signed.and_then(|signed| signed.session).as_deref() == Some(id.as_str());
        let response = StatusCode::NO_CONTENT.into_response();
        Ok(if this && asked.cookie {
            with_cookie(response, cookie::set("", Duration::ZERO)?)
        } else {
            response
        })
    })
    .await
}
