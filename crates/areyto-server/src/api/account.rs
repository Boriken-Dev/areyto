//! Who is asking: the account a request's key, sign-in token or cookie names, its rights, what it was proved with and
//! how long a sign-in has left. A page asks it first, to know whether the browser's cookie still signs it in.

use areyto_api::guatiao::ToValue;

use super::{Answer, Asked, Shared, State, answer, blocking, identified};

/// The routes, merged into the API's.
pub(super) fn routes() -> axum::Router<Shared> {
    axum::Router::new().route("/api/v1/account", axum::routing::get(asking))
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
    /// The seconds the sign-in has left; none for a key.
    seconds: Option<u64>,
}

async fn asking(State(node): State<Shared>, asked: Asked) -> Answer {
    blocking(move || {
        let (person, signed) = identified(&node, &asked)?;
        let (by, seconds) = match signed {
            None => (KEY, None),
            Some(signed) => (signed.proof.method(), Some(signed.left.as_secs())),
        };
        Ok(answer(Asking {
            name: person.who.name,
            rights: person.rights,
            by: by.to_owned(),
            seconds,
        }))
    })
    .await
}
