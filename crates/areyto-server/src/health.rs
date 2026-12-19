//! Health for supervisors and load balancers: no key needed, nothing about the catalog's contents said.

use alloc::sync::Arc;

use areyto_core::Store as _;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::{Json, Router};
use serde_json::json;

use crate::node::Node;

extern crate alloc;

/// `GET /healthz`: 200 while the process answers.
pub async fn healthz() -> Response {
    Json(json!({ "status": "ok" })).into_response()
}

/// `GET /readyz`: 200 when the catalog answers a read of its newest tables, 503 when it fails, each with this
/// process's node id and roles. A catalog busy with a scan is ready: the scan is using it.
pub async fn readyz(State(node): State<Arc<Node>>) -> Response {
    let (identity, _) = node.identity();
    let id = identity.id;
    let leader = node.is_leader();
    let roles = node.roles();
    let answer = tokio::task::spawn_blocking(move || match node.try_store() {
        None => Ok(true),
        Some(store) => store.nodes().map(|_| false),
    })
    .await;
    match answer {
        Ok(Ok(busy)) => {
            Json(json!({ "status": "ready", "node": id, "roles": roles, "leader": leader, "busy": busy }))
                .into_response()
        }
        // Anyone may ask, so why stays in the log.
        Ok(Err(e)) => {
            eprintln!("areyto: not ready: {e}");
            (
                StatusCode::SERVICE_UNAVAILABLE,
                Json(json!({ "status": "unavailable", "node": id, "roles": roles })),
            )
                .into_response()
        }
        Err(_) => (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({ "status": "unavailable", "node": id, "roles": roles })),
        )
            .into_response(),
    }
}

/// The health routes, for the API's router.
pub fn routes() -> Router<Arc<Node>> {
    Router::new()
        .route("/healthz", axum::routing::get(healthz))
        .route("/readyz", axum::routing::get(readyz))
}
