//! The client certificates an account signs in with: a person pins the one they present, lists their own and removes
//! them; whoever manages the catalog sees those presented that nobody pinned.

use areyto_api::guatiao::{FromValue, ToValue};
use axum::extract::Path;
use axum::http::StatusCode;
use axum::response::IntoResponse as _;
use coqui_access::{methods, purposes};

use super::sign_in::{certificate_of, offers, tried, unasked};
use super::{Answer, ApiError, Model, Person, Shared, State, answer, blocking, rights};
use crate::access::PinError;
use crate::caller::{Caller, Forwarded};

/// The routes, merged into the API's.
pub(super) fn routes() -> axum::Router<Shared> {
    use axum::routing::{delete, get};
    axum::Router::new()
        .route("/api/v1/account/certificates", get(own).put(enrol))
        .route("/api/v1/account/certificates/{fingerprint}", delete(remove))
        .route("/api/v1/certificates/waiting", get(waiting))
}

/// `GET /api/v1/account/certificates`.
#[derive(Debug, ToValue)]
#[map(crate = ::areyto_api::guatiao)]
struct Own {
    /// Whether a certificate signs anybody in from where the caller is.
    taken: bool,
    certificates: Vec<Certificate>,
}

/// One of the caller's certificates.
#[derive(Debug, ToValue)]
#[map(crate = ::areyto_api::guatiao)]
struct Certificate {
    /// `sha256:<hex>`.
    fingerprint: String,
    /// Whether this request came with it.
    presented: bool,
}

/// `PUT /api/v1/account/certificates`: the caller's password again, so whoever finds a signed-in device cannot leave a
/// certificate behind. No `Debug`.
#[derive(FromValue)]
#[map(crate = ::areyto_api::guatiao, deny_unknown_fields)]
struct Again {
    password: String,
}

/// `GET /api/v1/certificates/waiting`.
#[derive(Debug, ToValue)]
#[map(crate = ::areyto_api::guatiao)]
struct Waiting {
    waiting: Vec<Waits>,
}

/// A certificate presented that nobody pinned.
#[derive(Debug, ToValue)]
#[map(crate = ::areyto_api::guatiao)]
struct Waits {
    /// `sha256:<hex>`.
    fingerprint: String,
    /// Where it was presented from, when known.
    address: Option<String>,
    /// When, in seconds since the Unix epoch.
    seen_unix: Option<i64>,
}

impl From<PinError> for ApiError {
    fn from(e: PinError) -> ApiError {
        match e {
            PinError::NoAccount(name) => ApiError::NotFound(format!("account `{name}`")),
            PinError::NotAFingerprint => ApiError::BadRequest(e.to_string()),
            PinError::Refused(why) => ApiError::Conflict(why),
            PinError::Failed(e) => ApiError::Internal(e.to_string()),
        }
    }
}

async fn own(State(node): State<Shared>, person: Person, caller: Caller) -> Answer {
    let presented = match &caller.certificate {
        Forwarded::Certificate(presented) => Some(presented.fingerprint()),
        Forwarded::Absent | Forwarded::Unreadable => None,
    };
    let taken = offers(
        &node.gate(),
        purposes::SIGN_IN,
        methods::CERTIFICATE,
        caller.address,
    )
    .is_ok();
    blocking(move || {
        let certificates = node
            .access
            .pins_of(&person.who.person)
            .map_err(|e| ApiError::Internal(e.to_string()))?
            .into_iter()
            .map(|fingerprint| Certificate {
                presented: presented.as_ref() == Some(&fingerprint),
                fingerprint,
            })
            .collect();
        Ok(answer(Own {
            taken,
            certificates,
        }))
    })
    .await
}

async fn enrol(
    State(node): State<Shared>,
    person: Person,
    caller: Caller,
    body: Result<Model<Again>, ApiError>,
) -> Answer {
    let gate = node.gate();
    let address = caller.address;
    offers(&gate, purposes::ENROL, methods::PASSWORD, address)?;
    let fingerprint = certificate_of(&caller)?.fingerprint();
    let Model(Again { password }) = body?;
    let account = person.who.name.clone();
    let judge = {
        let (node, gate) = (node.clone(), gate.clone());
        move || {
            Ok(node
                .access
                .by_password(&person.who.name, &password)
                .map_err(|e| unasked(&e))?
                .filter(|who| who.person == person.who.person)
                .filter(|who| gate.allows(purposes::ENROL, methods::PASSWORD, address, who)))
        }
    };
    let who = tried(
        &gate,
        address,
        Some(&account),
        None,
        ApiError::Unauthorized,
        judge,
    )
    .await?;
    blocking(move || {
        let pinned = node.access.pin_to(&who, &fingerprint)?;
        Ok(answer(Certificate {
            fingerprint: pinned.fingerprint,
            presented: true,
        }))
    })
    .await
}

async fn remove(
    State(node): State<Shared>,
    person: Person,
    Path(fingerprint): Path<String>,
) -> Answer {
    blocking(move || {
        if node.access.unpin_own(&person.who.person, &fingerprint)? {
            Ok(StatusCode::NO_CONTENT.into_response())
        } else {
            Err(ApiError::NotFound(format!("certificate {fingerprint}")))
        }
    })
    .await
}

async fn waiting(State(node): State<Shared>, person: Person) -> Answer {
    person.needs(rights::MANAGE)?;
    blocking(move || {
        let waiting = node
            .access
            .waiting()
            .map_err(|e| ApiError::Internal(e.to_string()))?
            .into_iter()
            .map(|shown| Waits {
                fingerprint: shown.shown,
                address: shown.peer,
                seen_unix: shown.seen_unix,
            })
            .collect();
        Ok(answer(Waiting { waiting }))
    })
    .await
}
