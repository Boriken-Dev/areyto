//! Signing in, with an account's name and password or with a client certificate a trusted proxy forwarded, for a token
//! every other route takes as its bearer; and signing out, which revokes it for every process on the catalog.
//!
//! What may be tried from where, and how often, is the node's [`Gate`]'s to say, and is asked first: a method not
//! offered to the caller is refused before any account or directory hears of it. The token is a ticket signed with the
//! catalog's key that names the account's id and how the sign-in was made, and lasts `[access] sign_in_s`. Each request
//! looks the account up again and asks the rules again ([`resumed`]), so removing or disabling the account, removing
//! the certificate's pin, or using a sign-in from where it would not be allowed ends it. With `?cookie=true` the token is
//! also set as the browser's cookie ([`cookie`]).

use core::net::IpAddr;
use core::time::Duration;

use areyto_api::guatiao::{FromValue, ToValue};
use axum::extract::Query as Params;
use axum::extract::rejection::QueryRejection;
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse as _, Response};
use coqui_access::{methods, purposes};

use super::{Answer, ApiError, Asked, Model, Shared, State, answer, blocking, cookie, person_of};
use crate::access::{Judged, Who};
use crate::caller::{Caller, Forwarded, Presented};
use crate::gate::Gate;
use crate::node::{Node, Proof};

/// The routes, merged into the API's.
pub(super) fn routes() -> axum::Router<Shared> {
    use axum::routing::{get, post};
    axum::Router::new()
        .route(
            "/api/v1/sign-in",
            get(offered).post(with_password).delete(sign_out),
        )
        .route("/api/v1/sign-in/certificate", post(with_certificate))
}

/// `GET /api/v1/sign-in`: how the caller may sign in.
#[derive(Debug, ToValue)]
#[map(crate = ::areyto_api::guatiao)]
struct Offered {
    /// `password` and `certificate`, those offered from where the caller is.
    methods: Vec<String>,
    /// Whether the caller's request came with a client certificate.
    certificate: bool,
}

/// A name and password. No `Debug`: it holds the password.
#[derive(FromValue)]
#[map(crate = ::areyto_api::guatiao, deny_unknown_fields)]
struct Credentials {
    name: String,
    password: String,
}

/// A sign-in's answer: the token, how many seconds it lasts, and the account's name and rights. No `Debug`: it holds
/// the token.
#[derive(ToValue)]
#[map(crate = ::areyto_api::guatiao)]
struct SignedIn {
    token: String,
    seconds: u64,
    name: String,
    rights: Vec<String>,
}

/// A sign-in's query.
#[derive(Debug, serde::Deserialize)]
struct CookieParam {
    /// Also set the token as the browser's cookie.
    #[serde(default)]
    cookie: bool,
}

/// Whether the caller wants the cookie, which only a page of the node's own may ask for.
fn wanted(
    node: &Node,
    param: Result<Params<CookieParam>, QueryRejection>,
    headers: &HeaderMap,
) -> Result<bool, ApiError> {
    let Params(CookieParam { cookie }) = param?;
    if cookie {
        cookie::from_own_page(node, headers)?;
    }
    Ok(cookie)
}

async fn offered(State(node): State<Shared>, caller: Caller) -> Answer {
    Ok(answer(Offered {
        methods: node.gate().offers(purposes::SIGN_IN, caller.address),
        certificate: caller.certificate != Forwarded::Absent,
    }))
}

/// Refuses `method` when the rules do not offer it for `purpose` to someone at `address`.
pub(super) fn offers(
    gate: &Gate,
    purpose: &str,
    method: &str,
    address: Option<IpAddr>,
) -> Result<(), ApiError> {
    if gate.offers(purpose, address).iter().any(|m| m == method) {
        Ok(())
    } else {
        Err(ApiError::NotOffered(method.to_string()))
    }
}

/// The certificate the caller's proxy forwarded, within its dates.
pub(super) fn certificate_of(caller: &Caller) -> Result<&Presented, ApiError> {
    match &caller.certificate {
        Forwarded::Absent | Forwarded::Unreadable => Err(ApiError::NoCertificate),
        Forwarded::Certificate(presented) if presented.expired(now()) => Err(ApiError::Expired),
        Forwarded::Certificate(presented) => Ok(presented),
    }
}

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
}

/// Runs `judge` as one try from `address` at `account` (`None` for a certificate), held to the gate's limits: refused
/// unasked past them, slowed when the account is failing, and answered no sooner than a refusal takes. `Ok(None)` is a
/// refusal, answered as `refused`; a judge that could not find out is no failure of the caller's.
pub(super) async fn tried<T: Send + 'static>(
    gate: &Gate,
    address: Option<IpAddr>,
    account: Option<&str>,
    refused: ApiError,
    judge: impl FnOnce() -> Result<Option<T>, ApiError> + Send + 'static,
) -> Result<T, ApiError> {
    let throttle = gate.throttle();
    let attempt = throttle
        .begin(address, account)
        .ok_or(ApiError::TooManyTries)?;
    let least = tokio::time::Instant::now() + throttle.limits().refusal();
    if attempt.wait > Duration::ZERO {
        tokio::time::sleep(attempt.wait).await;
    }
    match blocking(judge).await {
        Ok(Some(judged)) => {
            throttle.succeeded(&attempt);
            Ok(judged)
        }
        Ok(None) => {
            tokio::time::sleep_until(least).await;
            Err(refused)
        }
        Err(e) => {
            throttle.succeeded(&attempt);
            Err(e)
        }
    }
}

/// Accounts that could not be read while judging who asks, logged: "could not find out" (503), never a refusal, and
/// whoever asked is told only that.
pub(super) fn unasked(e: &impl core::fmt::Display) -> ApiError {
    eprintln!("areyto: who asks could not be found out: {e}");
    ApiError::Unavailable("the accounts could not be read; try again later".to_string())
}

/// The answer to a sign-in as `who`, by `proof`, lasting at most until `until` (seconds since the Unix epoch), its token
/// set as the browser's cookie too when `cookie`.
fn signed_in(
    node: &Node,
    who: Who,
    proof: &Proof,
    until: Option<i64>,
    cookie: bool,
) -> Result<Response, ApiError> {
    let most = until.map(|until| Duration::from_secs(u64::try_from(until - now()).unwrap_or(0)));
    let (token, lasts) = node.sign_in(&who.person, proof, most)?;
    let set = cookie.then(|| cookie::set(&token, lasts));
    let mut response = answer(SignedIn {
        token,
        seconds: lasts.as_secs(),
        rights: node.access.rights(&who),
        name: who.name,
    });
    if let Some(set) = set {
        response.headers_mut().insert(header::SET_COOKIE, set?);
    }
    Ok(response)
}

async fn with_password(
    State(node): State<Shared>,
    caller: Caller,
    param: Result<Params<CookieParam>, QueryRejection>,
    headers: HeaderMap,
    body: Result<Model<Credentials>, ApiError>,
) -> Answer {
    let gate = node.gate();
    offers(&gate, purposes::SIGN_IN, methods::PASSWORD, caller.address)?;
    let cookie = wanted(&node, param, &headers)?;
    let Model(Credentials { name, password }) = body?;
    let judge = {
        let (node, gate, name) = (node.clone(), gate.clone(), name.clone());
        move || {
            // A wrong password, an unknown name, a disabled account and one the rules want more of are refused alike.
            Ok(node
                .access
                .by_password(&name, &password)
                .map_err(|e| unasked(&e))?
                .filter(|who| {
                    gate.allows(purposes::SIGN_IN, methods::PASSWORD, caller.address, who)
                }))
        }
    };
    let who = tried(
        &gate,
        caller.address,
        Some(&name),
        ApiError::Unauthorized,
        judge,
    )
    .await?;
    blocking(move || signed_in(&node, who, &Proof::Password, None, cookie)).await
}

async fn with_certificate(
    State(node): State<Shared>,
    caller: Caller,
    param: Result<Params<CookieParam>, QueryRejection>,
    headers: HeaderMap,
) -> Answer {
    let gate = node.gate();
    let address = caller.address;
    offers(&gate, purposes::SIGN_IN, methods::CERTIFICATE, address)?;
    let cookie = wanted(&node, param, &headers)?;
    let presented = certificate_of(&caller)?.clone();
    let until = presented.leaf.not_after;
    let proof = Proof::Certificate(presented.fingerprint());
    let judge = {
        let (node, gate) = (node.clone(), gate.clone());
        move || match node
            .access
            .by_certificate(&presented, address)
            .map_err(|e| unasked(&e))?
        {
            Judged::Expired => Err(ApiError::Expired),
            Judged::Unpinned => Ok(None),
            Judged::Account(who) => Ok(gate
                .allows(purposes::SIGN_IN, methods::CERTIFICATE, address, &who)
                .then_some(who)),
        }
    };
    let who = tried(&gate, address, None, ApiError::Unpinned, judge).await?;
    blocking(move || signed_in(&node, who, &proof, Some(until), cookie)).await
}

/// Who a sign-in's token is, asked of the accounts and the rules as they stand; one the rules no longer allow is
/// revoked.
pub(super) fn resumed(node: &Node, token: &str, caller: &Caller) -> Result<Who, ApiError> {
    let internal = |e: crate::access::AccessError| unasked(&e);
    let signed = node.signed_in(token).ok_or(ApiError::Unauthorized)?;
    let who = node
        .access
        .by_person(&signed.person)
        .map_err(internal)?
        .ok_or(ApiError::Unauthorized)?;
    if let Proof::Certificate(fingerprint) = &signed.proof
        && !node
            .access
            .holds_certificate(&who.person, fingerprint)
            .map_err(internal)?
    {
        return Err(ApiError::Unauthorized);
    }
    let method = signed.proof.method();
    if !node
        .gate()
        .allows(purposes::RESUME, method, caller.address, &who)
    {
        node.revoke_ticket(token);
        return Err(ApiError::Unauthorized);
    }
    Ok(who)
}

async fn sign_out(State(node): State<Shared>, asked: Asked) -> Answer {
    blocking(move || {
        person_of(&node, &asked)?;
        if node.signed_in(&asked.token).is_none() {
            return Err(ApiError::BadRequest(
                "a key is not a sign-in: rotate or remove it instead".to_string(),
            ));
        }
        node.revoke_ticket(&asked.token);
        let mut response = StatusCode::NO_CONTENT.into_response();
        if asked.cookie {
            let gone = cookie::set("", Duration::ZERO)?;
            response.headers_mut().insert(header::SET_COOKIE, gone);
        }
        Ok(response)
    })
    .await
}
