//! Signing in with an account's name and password, which coqui-access's password accounts judge, for a token every
//! other route takes as its bearer; and signing out, which revokes it for every process on the catalog.
//!
//! The token is a ticket signed with the catalog's key for [`SIGN_IN`](crate::tickets::SIGN_IN): it names the
//! account's id and lasts `[access] sign_in_s`. Each request looks the account up again, so removing or disabling it
//! ends its sign-ins.

use areyto_api::guatiao::{FromValue, ToValue};
use axum::http::{HeaderMap, StatusCode};
use axum::response::IntoResponse as _;

use super::{Answer, ApiError, Model, Person, Shared, State, answer, bearer, blocking};

/// The routes, merged into the API's.
pub(super) fn routes() -> axum::Router<Shared> {
    use axum::routing::post;
    axum::Router::new().route("/api/v1/sign-in", post(sign_in).delete(sign_out))
}

/// A name and password. No `Debug`: it holds the password.
#[derive(FromValue)]
#[map(crate = ::areyto_api::guatiao, deny_unknown_fields)]
struct Credentials {
    name: String,
    password: String,
}

/// `POST /api/v1/sign-in`: the token, how many seconds it lasts, and the account's name and rights. No `Debug`: it
/// holds the token.
#[derive(ToValue)]
#[map(crate = ::areyto_api::guatiao)]
struct SignedIn {
    token: String,
    seconds: u64,
    name: String,
    rights: Vec<String>,
}

async fn sign_in(State(node): State<Shared>, body: Result<Model<Credentials>, ApiError>) -> Answer {
    let Model(credentials) = body?;
    blocking(move || {
        // A wrong password, an unknown name and a disabled account are refused alike.
        let who = node
            .access
            .by_password(&credentials.name, &credentials.password)
            .map_err(|e| ApiError::Internal(e.to_string()))?
            .ok_or(ApiError::Unauthorized)?;
        let (token, lasts) = node.sign_in(&who.person)?;
        let rights = node.access.rights(&who);
        Ok(answer(SignedIn {
            token,
            seconds: lasts.as_secs(),
            name: who.name,
            rights,
        }))
    })
    .await
}

async fn sign_out(State(node): State<Shared>, person: Person, headers: HeaderMap) -> Answer {
    drop(person);
    let token = bearer(&headers).unwrap_or_default().to_string();
    blocking(move || {
        if node.signed_in(&token).is_none() {
            return Err(ApiError::BadRequest(
                "a key is not a sign-in: rotate or remove it instead".to_string(),
            ));
        }
        node.revoke_ticket(&token);
        Ok(StatusCode::NO_CONTENT.into_response())
    })
    .await
}
