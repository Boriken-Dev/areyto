//! Signing in, with an account's name and password or with a client certificate a trusted proxy forwarded, for a token
//! every other route takes as its bearer; and signing out: this sign-in, every other one of the account, or all of them.
//!
//! What may be tried from where, and how often, is the node's [`Gate`]'s to say, and is asked first: a method not
//! offered to the caller is refused before any account or directory hears of it. The token is a session's
//! ([`crate::signins`]): it lasts as `[access] sign_in_s` and `sign_in_idle_s` say, never past the certificate it was
//! made with. Each request looks the account up again and asks the rules again ([`resumed`]), so removing or disabling
//! the account, signing out everywhere, removing the certificate's pin, or using a sign-in from where it would not be
//! allowed ends it. With `?cookie=true` the token is also set as the browser's cookie ([`cookie`]).
//!
//! A full sign-in answers a mark of the device it came from (and sets it as a cookie of its own with `?cookie=true`);
//! presented with a later password, it counts that device's tries apart from everyone else's.
//!
//! The routes a person signs in by ([`signing_in`]) answer coqui-access's [`SignInReply`], refusals included
//! ([`Refused`]), as every host of that library does, so one client reads them all.

extern crate alloc;

use alloc::sync::Arc;
use core::net::IpAddr;
use core::time::Duration;

use areyto_api::guatiao::{FromValue, ToValue};
use axum::extract::rejection::QueryRejection;
use axum::extract::{Query as Params, Request};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use coqui_access::{methods, purposes};
use coqui_access_kit::throttle::{self, Device, Limit, Origin, Subject};
use coqui_access_signin::{Refusal, SignInReply};

use super::account::{renewed, with_cookie};
use super::{
    Answer, ApiError, Asked, Model, Shared, State, answer, answer_with, blocking, cookie,
    identified, valued,
};
use crate::access::{Judged, Who};
use crate::caller::{Caller, Forwarded, Presented};
use crate::gate::{DEVICE_LASTS, Gate};
use crate::negotiate::chosen;
use crate::node::{Node, Proof, SignIn};
use crate::signins::Made;

/// The routes that end sign-ins, merged into the API's.
pub(super) fn routes() -> axum::Router<Shared> {
    use axum::routing::{delete, post};
    axum::Router::new()
        .route("/api/v1/sign-in", delete(sign_out))
        .route("/api/v1/sign-out", post(signing_out))
}

/// The routes a person signs in by, which answer a [`SignInReply`] however they answer: they refuse an `Accept` they
/// cannot meet themselves.
pub(super) fn signing_in() -> axum::Router<Shared> {
    use axum::routing::{get, post};
    axum::Router::new()
        .route("/api/v1/sign-in", get(offered).post(with_password))
        .route("/api/v1/sign-in/certificate", post(with_certificate))
        .route_layer(axum::middleware::from_fn(acceptable))
}

async fn acceptable(request: Request, next: Next) -> Response {
    if chosen(request.headers()).is_some() {
        next.run(request).await
    } else {
        Refused(ApiError::NotAcceptable).into_response()
    }
}

/// What the routes of [`signing_in`] answer.
type Reply = Result<Response, Refused>;

/// A refusal to sign somebody in: the error's status and headers, and [`SignInReply::Refused`] in place of its model.
struct Refused(ApiError);

impl From<ApiError> for Refused {
    fn from(error: ApiError) -> Self {
        Refused(error)
    }
}

impl Refused {
    /// The library's word where it has one that means it, which every client knows; else the error's own code.
    fn reason(&self) -> &'static str {
        match &self.0 {
            ApiError::Unauthorized => Refusal::Failed.as_str(),
            ApiError::NoCertificate => Refusal::NoCertificate.as_str(),
            ApiError::Expired => Refusal::CertificateExpired.as_str(),
            ApiError::Unpinned => Refusal::CertificateNotEnrolled.as_str(),
            ApiError::NotOffered(_) => Refusal::NotOffered.as_str(),
            ApiError::TooManyTries(_) => Refusal::TooManyAttempts.as_str(),
            // Whatever kept the node from answering, the person can only try again.
            ApiError::Unavailable(_) | ApiError::Busy(_) | ApiError::Internal(_) => {
                Refusal::Unavailable.as_str()
            }
            other => other.code(),
        }
    }

    /// How long to wait before trying again, where the node knows and may say.
    fn again_in_s(&self) -> Option<u64> {
        match self.0 {
            ApiError::TooManyTries(seconds) => seconds,
            ApiError::Busy(seconds) => Some(seconds),
            _ => None,
        }
    }
}

impl IntoResponse for Refused {
    fn into_response(self) -> Response {
        let again = self.again_in_s();
        // No sign-in waits between two steps here, so none ends with a refusal.
        let reply = SignInReply::refused_with(self.reason(), false, again);
        let mut response = answer_with(self.0.status(), reply);
        self.0.head(response.headers_mut());
        if let Some(seconds) = again {
            response
                .headers_mut()
                .insert(header::RETRY_AFTER, HeaderValue::from(seconds));
        }
        response
    }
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

/// What a sign-in answers as its `data`: the token, how many seconds it lasts, the account's name and rights, and the
/// mark of the device it came from. No `Debug`: it holds the token.
#[derive(ToValue)]
#[map(crate = ::areyto_api::guatiao)]
struct SignedIn {
    token: String,
    seconds: u64,
    name: String,
    rights: Vec<String>,
    device: Option<String>,
}

/// What the first question answers as its `data` to somebody signed in already: what [`SignedIn`] says, without what
/// they hold themselves.
#[derive(Debug, ToValue)]
#[map(crate = ::areyto_api::guatiao)]
struct Standing {
    /// The seconds the sign-in has left unless used again; none for a key, which lasts until it is removed.
    seconds: Option<u64>,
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

/// `GET /api/v1/sign-in`: who the request's cookie or bearer signs in already, else how the caller may sign in.
async fn offered(
    State(node): State<Shared>,
    caller: Caller,
    asked: Result<Asked, ApiError>,
) -> Reply {
    if let Ok(asked) = asked
        && let Some((standing, cookie)) = standing(node.clone(), asked).await?
    {
        let response = answer(SignInReply::done_with(valued(&standing)?));
        return Ok(match cookie {
            Some(set) => with_cookie(response, set),
            None => response,
        });
    }
    let carried = caller.certificate != Forwarded::Absent;
    let offered = node.gate().offered(purposes::SIGN_IN, caller.address);
    Ok(answer(SignInReply::more(
        offered.certificate(Some(carried)),
    )))
}

/// Who `asked` carries a key or a sign-in of, and the browser's cookie to set again when it came in it; `None` for
/// nobody, as one that ended.
async fn standing(
    node: Shared,
    asked: Asked,
) -> Result<Option<(Standing, Option<HeaderValue>)>, ApiError> {
    blocking(move || match renewed(&node, &asked) {
        Ok((person, signed, cookie)) => {
            let standing = Standing {
                seconds: signed.map(|signed| signed.left.as_secs()),
                name: person.who.name,
                rights: person.rights,
            };
            Ok(Some((standing, cookie)))
        }
        Err(ApiError::Unauthorized) => Ok(None),
        Err(why) => Err(why),
    })
    .await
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

/// The seconds a visitor `refused` past a limit is told to wait: those of a limit their own tries alone reached. One
/// that counts other people's tries too would tell when they made them: an account's from everywhere, a network's, and
/// any limit of a visitor whose address is not known, who is counted with every other such one.
/// The throttle does not say when it had no room for one more visitor and counted them with others.
fn told(refused: &throttle::Refused, address: Option<IpAddr>) -> Option<u64> {
    let own = match refused.limit {
        Limit::Account | Limit::Address => address.is_some(),
        // `Held` counts nobody's tries: the node has too many waiting.
        Limit::Device | Limit::Held => true,
        _ => false,
    };
    own.then_some(refused.clears_in.as_secs())
}

/// Runs `judge` as one try from `address` (and the known `device`, when it is one) at `account` with a password, or with
/// a certificate when `None`, held to the gate's limits: refused unasked past them, slowed when the account is failing,
/// and answered no sooner than a refusal takes, unless it passes. `Ok(None)` is a refusal, answered as `refused`; a judge
/// that could not find out is no failure of the caller's and counts no try.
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
            return Err(ApiError::TooManyTries(told(&refusal, address)));
        }
    };
    if attempt.wait > Duration::ZERO {
        tokio::time::sleep(attempt.wait).await;
    }
    // From here, or the wait would use it up and the answer would come as soon as it is judged, which takes as long as
    // the kind of account does.
    let refusal = Duration::from_secs(gate.throttle().limits().refusal_s);
    let least = tokio::time::Instant::now() + refusal;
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
            // No sooner than a refusal, as only some accounts need what could not be asked.
            tokio::time::sleep_until(least).await;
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

/// The longest `User-Agent` read: what a device is called comes from its first words.
const AGENT_MOST: usize = 512;

/// The request's `User-Agent`, at most [`AGENT_MOST`] bytes of it; untrusted.
pub(super) fn agent(headers: &HeaderMap) -> Option<String> {
    let text = headers.get(header::USER_AGENT)?.to_str().ok()?;
    let mut end = text.len().min(AGENT_MOST);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    Some(text[..end].to_owned())
}

/// The answer to a sign-in as `who`, by `proof`, lasting at most until `until` (seconds since the Unix epoch), with a
/// mark of the device it came from; its token and the mark set as the browser's cookies too when `cookie`.
fn signed_in(
    node: &Node,
    who: Who,
    proof: &Proof,
    until: Option<i64>,
    cookie: bool,
    asked: (Option<String>, Option<IpAddr>),
) -> Result<Response, ApiError> {
    let generation = node
        .access
        .generation_made(&who.name)
        .map_err(|e| unasked(&e))?;
    let (agent, address) = asked;
    node.sign_ins.answered(&who);
    let (token, signed) = node.sign_ins.make(&Made {
        who: &who,
        proof,
        certificate_until: until,
        page: cookie,
        agent: agent.as_deref(),
        from: address.map(|address| address.to_string()),
    })?;
    let device = node.gate().mark(&who.name, generation);
    let mut set = Vec::new();
    if cookie {
        set.push(cookie::set(&token, signed.left)?);
        if let Some(device) = &device {
            set.push(cookie::set_device(device, DEVICE_LASTS)?);
        }
    }
    let signed_in = SignedIn {
        token,
        seconds: signed.left.as_secs(),
        rights: node.access.rights(&who),
        name: who.name,
        device,
    };
    let mut response = answer(SignInReply::done_with(valued(&signed_in)?));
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
) -> Reply {
    let gate = node.gate();
    offers(&gate, purposes::SIGN_IN, methods::PASSWORD, caller.address)?;
    let cookie = wanted(&node, param, &headers)?;
    let Model(Credentials {
        name,
        password,
        device,
    }) = body?;
    let mark = device.or_else(|| cookie::device(&headers).map(str::to_owned));
    let asked = (agent(&headers), caller.address);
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
    Ok(blocking(move || signed_in(&node, who, &Proof::Password, None, cookie, asked)).await?)
}

async fn with_certificate(
    State(node): State<Shared>,
    caller: Caller,
    param: Result<Params<CookieParam>, QueryRejection>,
    headers: HeaderMap,
) -> Reply {
    let gate = node.gate();
    let address = caller.address;
    offers(&gate, purposes::SIGN_IN, methods::CERTIFICATE, address)?;
    let cookie = wanted(&node, param, &headers)?;
    let presented = certificate_of(&caller)?.clone();
    let until = presented.leaf.not_after;
    let proof = Proof::Certificate(presented.fingerprint());
    let asked = (agent(&headers), address);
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
    Ok(blocking(move || signed_in(&node, who, &proof, Some(until), cookie, asked)).await?)
}

/// Who a sign-in's token is, and the sign-in, asked of the accounts and the rules as they stand; one they no longer
/// allow is ended. A use is noted off the request.
pub(super) fn resumed(
    node: &Node,
    token: &str,
    caller: &Caller,
) -> Result<(Who, SignIn), ApiError> {
    let internal = |e: crate::access::AccessError| unasked(&e);
    let Some((standing, note)) = node.sign_ins.check(token)? else {
        return legacy(node, token, caller);
    };
    let person = standing.person().to_owned();
    let ended = || {
        if let Err(e) = node.sign_ins.end_id(&person, standing.id()) {
            eprintln!("areyto: a sign-in that no longer stands was not ended: {e}");
        }
        ApiError::Unauthorized
    };
    // Past its certificate's end.
    let Some(signed) = node.sign_ins.sign_in(&standing, note.as_ref()) else {
        return Err(ended());
    };
    // Removed or disabled, here or in the directory.
    let Some(who) = node.sign_ins.who(&person)? else {
        return Err(ended());
    };
    // A certificate accepted by its fingerprint's pin is asked again by it: the pin may be gone.
    if let Proof::Certificate(fingerprint) = &signed.proof
        && standing.marks().certificate_pinned == Some(true)
        && !node
            .access
            .holds_certificate(&who.person, fingerprint)
            .map_err(internal)?
    {
        return Err(ended());
    }
    if !node.gate().allows(
        purposes::RESUME,
        signed.proof.method(),
        caller.address,
        &who,
    ) {
        return Err(ended());
    }
    node.sign_ins
        .used(&standing, caller.address.map(|address| address.to_string()));
    Ok((who, signed))
}

/// [`resumed`] for a sign-in made before sessions ([`crate::node::Legacy`]): it stands until its own end, and is never
/// listed. This goes when [`Node::legacy_sign_in`] does.
fn legacy(node: &Node, token: &str, caller: &Caller) -> Result<(Who, SignIn), ApiError> {
    let internal = |e: crate::access::AccessError| unasked(&e);
    let signed = node.legacy_sign_in(token).ok_or(ApiError::Unauthorized)?;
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
    let until = node
        .now()
        .saturating_add(i64::try_from(signed.left.as_secs()).unwrap_or(i64::MAX));
    Ok((
        who,
        SignIn {
            person: signed.person,
            proof: signed.proof,
            session: None,
            left: signed.left,
            until: Some(until),
        },
    ))
}

/// `POST /api/v1/sign-out`'s query.
#[derive(Debug, serde::Deserialize)]
struct Everywhere {
    /// End every sign-in of the account, wherever it was made, and forget the devices it was made from.
    #[serde(default)]
    everywhere: bool,
    /// End every sign-in of the account but this one.
    #[serde(default)]
    others: bool,
}

/// Which sign-ins a sign-out ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Ending {
    /// The one the request came with.
    This,
    /// Every other one of the account.
    Others,
    /// Every one of the account, and the marks of its devices.
    Everywhere,
}

async fn sign_out(State(node): State<Shared>, asked: Asked) -> Answer {
    signed_out(node, asked, Ending::This).await
}

async fn signing_out(
    State(node): State<Shared>,
    asked: Asked,
    param: Result<Params<Everywhere>, QueryRejection>,
) -> Answer {
    let Params(Everywhere { everywhere, others }) = param?;
    let ending = match (everywhere, others) {
        (true, true) => {
            return Err(ApiError::BadRequest(
                "`everywhere` and `others` cannot both be asked".to_string(),
            ));
        }
        (true, false) => Ending::Everywhere,
        (false, true) => Ending::Others,
        (false, false) => Ending::This,
    };
    signed_out(node, asked, ending).await
}

/// Ends the sign-in `asked` carries, every other one of its account, or, everywhere, every one, raising its account's
/// generation so every device's mark is nobody's. A key is no sign-in: it may end its account's, and stays.
async fn signed_out(node: Shared, asked: Asked, ending: Ending) -> Answer {
    blocking(move || {
        let (person, signed) = identified(&node, &asked)?;
        if signed.is_none() && ending == Ending::This {
            return Err(ApiError::BadRequest(
                "a key is not a sign-in: rotate or remove it instead".to_string(),
            ));
        }
        let session = signed.as_ref().and_then(|signed| signed.session.clone());
        match ending {
            Ending::Everywhere => {
                node.access
                    .end_sign_ins(&person.who.name)
                    .map_err(|e| ApiError::Internal(e.to_string()))?;
                node.sign_ins.end_all(&person.who.person, None)?;
            }
            Ending::Others => {
                node.sign_ins
                    .end_all(&person.who.person, session.as_deref())?;
            }
            Ending::This => {}
        }
        if ending != Ending::Others {
            match &signed {
                Some(SignIn {
                    session: Some(_), ..
                }) => {
                    node.sign_ins.end(&asked.token)?;
                }
                Some(SignIn { session: None, .. }) => node.revoke_ticket(&asked.token),
                None => {}
            }
        }
        let mut response = StatusCode::NO_CONTENT.into_response();
        if asked.cookie && ending != Ending::Others {
            let gone = cookie::set("", Duration::ZERO)?;
            response.headers_mut().insert(header::SET_COOKIE, gone);
        }
        Ok(response)
    })
    .await
}

#[cfg(test)]
mod tests {
    use tower::ServiceExt as _;

    use super::*;

    /// The status, `Retry-After` and body `error` answers a sign-in with, in JSON.
    async fn answered(error: ApiError) -> (StatusCode, Option<String>, String) {
        let refused = move || async move { Refused(error) };
        let routes = axum::Router::<()>::new()
            .route("/", axum::routing::get(refused))
            .layer(axum::middleware::from_fn(crate::negotiate::render));
        let request = Request::new(axum::body::Body::empty());
        let Ok(response) = routes.oneshot(request).await;
        let after = response.headers().get(header::RETRY_AFTER);
        let after = after.map(|value| value.to_str().expect("digits").to_owned());
        let status = response.status();
        let body = axum::body::to_bytes(response.into_body(), 1024).await;
        let body = String::from_utf8(body.expect("a body").to_vec()).expect("text");
        (status, after, body)
    }

    #[tokio::test]
    async fn a_busy_node_says_the_same_seconds_in_the_header_and_in_the_answer() {
        let (status, after, body) = answered(ApiError::Busy(7)).await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(after.as_deref(), Some("7"));
        assert!(body.contains(r#""reason":"unavailable""#), "{body}");
        assert!(body.contains(r#""again_in_s":7"#), "{body}");
    }

    #[tokio::test]
    async fn a_failure_of_the_nodes_own_is_no_refusal_of_the_person() {
        let (status, after, body) = answered(ApiError::Internal("why".to_owned())).await;
        assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
        assert_eq!(after, None);
        assert!(body.contains(r#""reason":"unavailable""#), "{body}");
        assert!(!body.contains("why"), "{body}");
    }

    /// How long a refusal takes at an account whose tries wait a second, judged for `judging`.
    async fn refused_in(judging: Duration) -> Duration {
        let mut limits = coqui_access_kit::ThrottleLimits::DEFAULT;
        (limits.slow_after, limits.slow_s, limits.refusal_s) = (0, 1, 1);
        let access = crate::config::Access {
            throttle: crate::config::Throttle(limits),
            ..crate::config::Access::default()
        };
        let gate = Arc::new(Gate::new(&access).expect("a gate"));
        let judge = move || {
            std::thread::sleep(judging);
            Ok(None::<()>)
        };
        let begun = std::time::Instant::now();
        let refused = ApiError::Unauthorized;
        let address = Some(IpAddr::from([10, 1, 2, 3]));
        let answer = tried(&gate, address, Some("ana"), None, refused, judge).await;
        assert_eq!(answer, Err(ApiError::Unauthorized));
        begun.elapsed()
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn where_tries_wait_a_refusal_does_not_show_how_long_judging_took() {
        let judging = Duration::from_millis(800);
        let (at_once, late) = tokio::join!(refused_in(Duration::ZERO), refused_in(judging));
        // A second's wait, then a refusal's second.
        let least = Duration::from_secs(2);
        assert!(at_once >= least, "{at_once:?}");
        assert!(late >= least, "{late:?}");
        assert!(late.abs_diff(at_once) < judging / 2, "{at_once:?} {late:?}");
    }

    #[test]
    fn a_sign_in_printed_for_a_log_shows_neither_its_token_nor_its_device() {
        let signed_in = SignedIn {
            token: "the-token".to_owned(),
            seconds: 60,
            name: "ana".to_owned(),
            rights: Vec::new(),
            device: Some("the-mark".to_owned()),
        };
        let reply = SignInReply::done_with(valued(&signed_in).expect("a value"));
        let printed = format!("{reply:?}");
        for secret in ["the-token", "the-mark"] {
            assert!(!printed.contains(secret), "{printed}");
        }
    }
}
