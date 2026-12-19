//! Health for supervisors and load balancers: no key needed, nothing about the catalog's contents said.

use alloc::sync::Arc;

use areyto_api::guatiao::ToValue;
use areyto_core::Store as _;
use axum::Router;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::Response;

use crate::negotiate::{answer, answer_with};
use crate::node::Node;

extern crate alloc;

/// What `/healthz` and `/readyz` answer: `ok`, `ready` or `unavailable`, and for `/readyz` this process's node id
/// and roles, and when ready whether it leads and whether its catalog is busy.
#[derive(Debug, Clone, PartialEq, Eq, ToValue)]
#[map(crate = ::areyto_api::guatiao)]
pub struct Health {
    /// `ok`, `ready` or `unavailable`.
    pub status: String,
    /// The node's id.
    pub node: Option<String>,
    /// Its roles.
    pub roles: Option<Vec<String>>,
    /// Whether it holds the `leader` lease.
    pub leader: Option<bool>,
    /// Whether a scan holds its catalog.
    pub busy: Option<bool>,
}

impl Health {
    fn status(status: &str) -> Health {
        Health {
            status: status.to_string(),
            node: None,
            roles: None,
            leader: None,
            busy: None,
        }
    }
}

/// `GET /healthz`: 200 while the process answers.
pub async fn healthz() -> Response {
    answer(Health::status("ok"))
}

/// `GET /readyz`: 200 when the catalog answers a read of its newest tables, 503 when it fails, each with this
/// process's node id and roles. A catalog busy with a scan is ready: the scan is using it.
pub async fn readyz(State(node): State<Arc<Node>>) -> Response {
    let (identity, _) = node.identity();
    let id = identity.id;
    let leader = node.is_leader();
    let roles = node.roles();
    let ready = tokio::task::spawn_blocking(move || match node.try_store() {
        None => Ok(true),
        Some(store) => store.nodes().map(|_| false),
    })
    .await;
    let unavailable = Health {
        node: Some(id.clone()),
        roles: Some(roles.clone()),
        ..Health::status("unavailable")
    };
    match ready {
        Ok(Ok(busy)) => answer(Health {
            node: Some(id),
            roles: Some(roles),
            leader: Some(leader),
            busy: Some(busy),
            ..Health::status("ready")
        }),
        // Anyone may ask, so why stays in the log.
        Ok(Err(e)) => {
            eprintln!("areyto: not ready: {e}");
            answer_with(StatusCode::SERVICE_UNAVAILABLE, unavailable)
        }
        Err(_) => answer_with(StatusCode::SERVICE_UNAVAILABLE, unavailable),
    }
}

/// The health routes, for the API's router.
pub fn routes() -> Router<Arc<Node>> {
    Router::new()
        .route("/healthz", axum::routing::get(healthz))
        .route("/readyz", axum::routing::get(readyz))
}
