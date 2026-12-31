//! Who is asking: the account a request's key, sign-in token or cookie names, its rights, what it was proved with and
//! how long a sign-in has left. A page asks it first, to know whether the browser's cookie still signs it in, and the
//! answer renews the cookie, so it never ends before its sign-in does.
//!
//! Where the account is signed in: each of its sign-ins, listed, and ended one by one.
//!
//! What a person changes of their own account: the password kept here, and the key; and the record they set for
//! themselves, kept by their account and read by their app alone.

use core::time::Duration;

use areyto_api::guatiao::{FromValue, Map, ToValue, Value};
use areyto_core::Store as _;
use axum::extract::Path;
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::IntoResponse as _;

use super::sign_in::{tried, unasked};
use super::{
    Answer, ApiError, Asked, Model, Person, Shared, State, answer, blocking, cookie, identified,
};
use crate::access::{Access, Change, Who, kinds};
use crate::caller::Caller;
use crate::node::{Node, SignIn, family};

/// The routes, merged into the API's.
pub(super) fn routes() -> axum::Router<Shared> {
    use axum::routing::{delete, get, post, put};
    axum::Router::new()
        .route("/api/v1/account", get(asking))
        .route("/api/v1/account/password", put(password))
        .route("/api/v1/account/key", post(key))
        .route("/api/v1/account/settings", get(settings).put(put_settings))
        .route("/api/v1/account/sessions", get(sessions))
        .route("/api/v1/account/sessions/{id}", delete(end))
}

/// How a key proved who it is: no sign-in, it lasts until it is removed.
const KEY: &str = "key";

/// Where an account the directory holds is kept.
const DIRECTORY: &str = "directory";

/// `GET /api/v1/account`.
#[derive(Debug, ToValue)]
#[map(crate = ::areyto_api::guatiao)]
struct Asking {
    /// The account's name.
    name: String,
    /// Every right it holds.
    rights: Vec<String>,
    /// What each of those rights allows, in words.
    may: Vec<String>,
    /// The groups it is in.
    groups: Vec<String>,
    /// Where it is kept: `password` or `key` here, or `directory`.
    kind: String,
    /// `password` or `certificate`, what the sign-in was made with; `key` for a key.
    by: String,
    /// The seconds the sign-in has left from now unless used again; none for a key.
    seconds: Option<u64>,
}

async fn asking(State(node): State<Shared>, asked: Asked) -> Answer {
    blocking(move || {
        let (person, signed, cookie) = renewed(&node, &asked)?;
        let by = signed.as_ref().map_or(KEY, |signed| signed.proof.method());
        let kind = kind_of(&node, &person.who)?;
        let may = Access::rights_said()
            .filter(|(right, _)| person.rights.iter().any(|held| held == right))
            .map(|(_, about)| about.to_owned())
            .collect();
        let response = answer(Asking {
            name: person.who.name,
            may,
            groups: person.who.groups,
            kind: kind.to_owned(),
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

/// Where the account `who` is kept: [`kinds::PASSWORD`] or [`kinds::KEY`] here, else the directory.
fn kind_of(node: &Node, who: &Who) -> Result<&'static str, ApiError> {
    let kept = node
        .access
        .account_kept(&who.name)
        .map_err(|e| unasked(&e))?;
    Ok(match kept {
        Some((kind, id)) if id == who.person => kind,
        _ => DIRECTORY,
    })
}

/// `PUT /api/v1/account/password`. No `Debug`: it holds passwords.
#[derive(FromValue)]
#[map(crate = ::areyto_api::guatiao, deny_unknown_fields)]
struct NewPassword {
    /// The password held now.
    password: String,
    new_password: String,
}

/// Changes the caller's password, kept here, once the present one is given; their other sign-ins end.
async fn password(
    State(node): State<Shared>,
    person: Person,
    caller: Caller,
    body: Result<Model<NewPassword>, ApiError>,
) -> Answer {
    let Model(NewPassword {
        password,
        new_password,
    }) = body?;
    if new_password.is_empty() {
        return Err(ApiError::BadRequest(
            "`new_password`: type a password".into(),
        ));
    }
    let gate = node.gate();
    let name = person.who.name.clone();
    let judge = {
        let (node, who) = (node.clone(), person.who.clone());
        move || {
            if kind_of(&node, &who)? != kinds::PASSWORD {
                return Err(ApiError::Conflict(
                    "this account has no password kept here".into(),
                ));
            }
            Ok(node
                .access
                .by_password(&who.name, &password)
                .map_err(|e| unasked(&e))?
                .filter(|found| found.person == who.person))
        }
    };
    let refused = ApiError::BadRequest("`password`: that is not your password".into());
    tried(&gate, caller.address, Some(&name), None, refused, judge).await?;
    blocking(move || {
        let change = Change {
            password: Some(&new_password),
            ..Change::default()
        };
        node.access
            .change(&person.who.name, &change)
            .map_err(|e| ApiError::BadRequest(format!("`new_password`: {e}")))?;
        let this = person
            .sign_in
            .as_ref()
            .map(|signed| signed.session.as_str());
        node.sign_ins.end_all(&person.who.person, this)?;
        Ok(StatusCode::NO_CONTENT.into_response())
    })
    .await
}

/// `POST /api/v1/account/key`: the caller's new key, answered once. No `Debug`: it holds the key.
#[derive(ToValue)]
#[map(crate = ::areyto_api::guatiao)]
struct NewKey {
    key: String,
}

async fn key(State(node): State<Shared>, person: Person) -> Answer {
    blocking(move || {
        if kind_of(&node, &person.who)? != kinds::KEY {
            return Err(ApiError::Conflict(
                "this account does not sign in with a key".into(),
            ));
        }
        let key = node
            .access
            .rotate_key(&person.who.name)
            .map_err(|e| ApiError::Internal(e.to_string()))?
            .ok_or_else(|| ApiError::NotFound(format!("key `{}`", person.who.name)))?;
        Ok(answer(NewKey { key }))
    })
    .await
}

/// `GET /api/v1/account/settings`: the record the caller last put, an empty one when they never did.
async fn settings(State(node): State<Shared>, person: Person) -> Answer {
    blocking(move || {
        let held = node.store().setting(family::ACCOUNT, &person.who.person)?;
        Ok(answer(held.unwrap_or_else(|| Map::new().into())))
    })
    .await
}

/// `PUT /api/v1/account/settings`: the caller's record, whole.
async fn put_settings(
    State(node): State<Shared>,
    person: Person,
    body: Result<Model<Value>, ApiError>,
) -> Answer {
    let Model(record) = body?;
    if Map::try_from(record.clone()).is_err() {
        return Err(ApiError::BadRequest("the settings are a map".into()));
    }
    blocking(move || {
        node.store()
            .put_setting(family::ACCOUNT, &person.who.person, &record)?;
        Ok(StatusCode::NO_CONTENT.into_response())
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
    let set = asked
        .cookie
        .then(|| cookie::set(&asked.token, signed.left))
        .transpose()?;
    Ok((person, Some(signed), set))
}

pub(super) fn with_cookie(
    mut response: axum::response::Response,
    set: HeaderValue,
) -> axum::response::Response {
    response.headers_mut().insert(header::SET_COOKIE, set);
    response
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
        let current = signed.map(|signed| signed.session);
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
        let this = signed.is_some_and(|signed| signed.session == id);
        let response = StatusCode::NO_CONTENT.into_response();
        Ok(if this && asked.cookie {
            with_cookie(response, cookie::set("", Duration::ZERO)?)
        } else {
            response
        })
    })
    .await
}
