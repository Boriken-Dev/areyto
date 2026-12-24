//! Signing in, with an account's name and password or with a client certificate a trusted proxy forwarded, for a token
//! every other route takes as its bearer; and signing out, which revokes it for every process on the catalog, or ends
//! every sign-in of the account.
//!
//! What may be tried from where, and how often, is the node's [`Gate`]'s to say, and is asked first: a method not
//! offered to the caller is refused before any account or directory hears of it. The token is a ticket signed with the
//! catalog's key that names the account's id, its sign-in generation and how the sign-in was made, and lasts
//! `[access] sign_in_s`. Each request looks the account up again and asks the rules again ([`resumed`]), so removing or
//! disabling the account, raising its generation, removing the certificate's pin, or using a sign-in from where it
//! would not be allowed ends it. With `?cookie=true` the token is also set as the browser's cookie ([`cookie`]).
//!
//! A full sign-in answers a mark of the device it came from (and sets it as a cookie of its own with `?cookie=true`);
//! presented with a later password, it counts that device's tries apart from everyone else's.

extern crate alloc;

use alloc::sync::Arc;
use core::net::IpAddr;
use core::time::Duration;

use areyto_api::guatiao::{FromValue, ToValue};
use axum::extract::Query as Params;
use axum::extract::rejection::QueryRejection;
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse as _, Response};
use coqui_access::{methods, purposes};
use coqui_access_kit::throttle::{Device, Origin, Subject};

use super::{Answer, ApiError, Asked, Model, Shared, State, answer, blocking, cookie, person_of};
use crate::access::{Judged, Who};
use crate::caller::{Caller, Forwarded, Presented};
use crate::gate::{DEVICE_LASTS, Gate};
use crate::node::{Node, Proof, SignIn};

/// The routes, merged into the API's.
pub(super) fn routes() -> axum::Router<Shared> {
    use axum::routing::{get, post};
    axum::Router::new()
        .route(
            "/api/v1/sign-in",
            get(offered).post(with_password).delete(sign_out),
        )
        .route("/api/v1/sign-in/certificate", post(with_certificate))
        .route("/api/v1/sign-out", post(signing_out))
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

/// A name and password, and the mark an earlier sign-in from this device answered (an app keeps it beside its token;
/// a browser sends its cookie). No `Debug`: it holds the password.
#[derive(FromValue)]
#[map(crate = ::areyto_api::guatiao, deny_unknown_fields)]
struct Credentials {
    name: String,
    password: String,
    device: Option<String>,
}

/// A sign-in's answer: the token, how many seconds it lasts, the account's name and rights, and the mark of the device
/// it came from. No `Debug`: it holds the token.
#[derive(ToValue)]
#[map(crate = ::areyto_api::guatiao)]
struct SignedIn {
    token: String,
    seconds: u64,
    name: String,
    rights: Vec<String>,
    device: Option<String>,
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

/// Runs `judge` as one try from `address` (and the known `device`, when it is one) at `account` with a password, or with
/// a certificate when `None`, held to the gate's limits: refused unasked past them, slowed when the account is failing,
/// and answered no sooner than a refusal takes. `Ok(None)` is a refusal, answered as `refused`; a judge that could not
/// find out is no failure of the caller's and counts no try.
pub(super) async fn tried<T: Send + 'static>(
    gate: &Arc<Gate>,
    address: Option<IpAddr>,
    account: Option<&str>,
    device: Option<Device>,
    refused: ApiError,
    judge: impl FnOnce() -> Result<Option<T>, ApiError> + Send + 'static,
) -> Result<T, ApiError> {
    // A throttle that counts on the catalog reads and writes it.
    let begun = {
        let (gate, account) = (Arc::clone(gate), account.map(str::to_owned));
        blocking(move || {
            let from = match &device {
                Some(device) => Origin::new(address).device(device),
                None => Origin::new(address),
            };
            let who = match &account {
                Some(name) => Subject::Account(name),
                None => Subject::Certificate,
            };
            Ok(gate.throttle().begin(from, who))
        })
        .await?
    };
    let attempt = match begun {
        Ok(attempt) => attempt,
        Err(refusal) => {
            tokio::time::sleep(refusal.answer_in).await;
            return Err(ApiError::TooManyTries);
        }
    };
    let refusal = Duration::from_secs(gate.throttle().limits().refusal_s);
    let least = tokio::time::Instant::now() + refusal;
    if attempt.wait > Duration::ZERO {
        tokio::time::sleep(attempt.wait).await;
    }
    let judged = blocking(judge).await;
    let gate = Arc::clone(gate);
    match judged {
        Ok(Some(judged)) => {
            blocking(move || {
                gate.throttle().succeeded(attempt);
                Ok(())
            })
            .await?;
            Ok(judged)
        }
        Ok(None) => {
            // Dropped, it stays a failure.
            drop(attempt);
            tokio::time::sleep_until(least).await;
            Err(refused)
        }
        Err(e) => {
            blocking(move || {
                gate.throttle().not_judged(attempt);
                Ok(())
            })
            .await?;
            Err(e)
        }
    }
}

/// The known device `mark` is for the account `name`, as the account's generation stands; `None` when it is none.
async fn known(node: &Shared, mark: Option<String>, name: &str) -> Option<Device> {
    let mark = mark?;
    let (node, name) = (node.clone(), name.to_owned());
    // A generation that cannot be read knows no device: the try counts as anyone's.
    blocking(move || {
        Ok(node
            .access
            .generation(&name)
            .ok()
            .flatten()
            .and_then(|generation| node.gate().known(&mark, &name, generation)))
    })
    .await
    .ok()
    .flatten()
}

/// Accounts that could not be read while judging who asks, logged: "could not find out" (503), never a refusal, and
/// whoever asked is told only that.
pub(super) fn unasked(e: &impl core::fmt::Display) -> ApiError {
    eprintln!("areyto: who asks could not be found out: {e}");
    ApiError::Unavailable("the accounts could not be read; try again later".to_string())
}

/// The answer to a sign-in as `who`, by `proof`, lasting at most until `until` (seconds since the Unix epoch), with a
/// mark of the device it came from; its token and the mark set as the browser's cookies too when `cookie`.
fn signed_in(
    node: &Node,
    who: Who,
    proof: &Proof,
    until: Option<i64>,
    cookie: bool,
) -> Result<Response, ApiError> {
    let most = until.map(|until| Duration::from_secs(u64::try_from(until - now()).unwrap_or(0)));
    let generation = node
        .access
        .generation_made(&who.name)
        .map_err(|e| unasked(&e))?;
    let (token, lasts) = node.sign_in(&who.person, generation, proof, most)?;
    let device = node.gate().mark(&who.name, generation);
    let mut set = Vec::new();
    if cookie {
        set.push(cookie::set(&token, lasts)?);
        if let Some(device) = &device {
            set.push(cookie::set_device(device, DEVICE_LASTS)?);
        }
    }
    let mut response = answer(SignedIn {
        token,
        seconds: lasts.as_secs(),
        rights: node.access.rights(&who),
        name: who.name,
        device,
    });
    for set in set {
        response.headers_mut().append(header::SET_COOKIE, set);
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
    let Model(Credentials {
        name,
        password,
        device,
    }) = body?;
    let mark = device.or_else(|| cookie::device(&headers).map(str::to_owned));
    let device = known(&node, mark, &name).await;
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
        device,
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
    let who = tried(&gate, address, None, None, ApiError::Unpinned, judge).await?;
    blocking(move || signed_in(&node, who, &proof, Some(until), cookie)).await
}

/// Who a sign-in's token is, and the sign-in, asked of the accounts and the rules as they stand; one the rules no
/// longer allow is revoked.
pub(super) fn resumed(
    node: &Node,
    token: &str,
    caller: &Caller,
) -> Result<(Who, SignIn), ApiError> {
    let internal = |e: crate::access::AccessError| unasked(&e);
    let signed = node.signed_in(token).ok_or(ApiError::Unauthorized)?;
    let who = node
        .access
        .by_person(&signed.person)
        .map_err(internal)?
        .ok_or(ApiError::Unauthorized)?;
    // A generation risen since, or none at all (the account was removed), ends it.
    if node.access.generation(&who.name).map_err(internal)? != Some(signed.generation) {
        return Err(ApiError::Unauthorized);
    }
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
    Ok((who, signed))
}

/// `POST /api/v1/sign-out`'s query.
#[derive(Debug, serde::Deserialize)]
struct Everywhere {
    /// End every sign-in of the account, wherever it was made, and forget the devices it was made from.
    #[serde(default)]
    everywhere: bool,
}

async fn sign_out(State(node): State<Shared>, asked: Asked) -> Answer {
    signed_out(node, asked, false).await
}

async fn signing_out(
    State(node): State<Shared>,
    asked: Asked,
    param: Result<Params<Everywhere>, QueryRejection>,
) -> Answer {
    let Params(Everywhere { everywhere }) = param?;
    signed_out(node, asked, everywhere).await
}

/// Revokes the sign-in `asked` carries and, `everywhere`, raises its account's generation: every sign-in of it ends for
/// every process on the catalog, and every device's mark is nobody's. A key is no sign-in; everywhere, it ends its
/// account's sign-ins and stays.
async fn signed_out(node: Shared, asked: Asked, everywhere: bool) -> Answer {
    blocking(move || {
        let person = person_of(&node, &asked)?;
        let signed = node.signed_in(&asked.token).is_some();
        if !signed && !everywhere {
            return Err(ApiError::BadRequest(
                "a key is not a sign-in: rotate or remove it instead".to_string(),
            ));
        }
        if everywhere {
            node.access
                .end_sign_ins(&person.who.name)
                .map_err(|e| ApiError::Internal(e.to_string()))?;
        }
        if signed {
            node.revoke_ticket(&asked.token);
        }
        let mut response = StatusCode::NO_CONTENT.into_response();
        if asked.cookie {
            let gone = cookie::set("", Duration::ZERO)?;
            response.headers_mut().insert(header::SET_COOKIE, gone);
        }
        Ok(response)
    })
    .await
}
