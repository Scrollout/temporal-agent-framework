//! HTTP layer of control-api: public API (`api/v1/main.tsp`) and ingest API
//! (`api/v1/internal.md`).
//!
//! T051 adds `POST /v1/runs`. T052 (read endpoints, SSE) and T053 (ingest) add their routes to
//! [`router`].

use std::sync::Arc;

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use serde::Serialize;

use crate::store::RunStore;
use crate::{ControlApiConfig, WorkflowStarter};

pub mod runs;

/// Shared state of all handlers.
pub(crate) struct AppState {
    pub config: ControlApiConfig,
    pub store: RunStore,
    pub starter: Arc<dyn WorkflowStarter>,
}

/// All routes of the service.
pub(crate) fn router(state: Arc<AppState>) -> axum::Router {
    axum::Router::new()
        .route("/v1/runs", post(runs::start))
        .with_state(state)
}

/// Problem details (RFC 9457), as `Problem` in `api/v1/main.tsp`.
#[derive(Debug, Serialize)]
struct Problem {
    #[serde(rename = "type")]
    kind: &'static str,
    title: &'static str,
    status: u16,
    detail: String,
}

/// A `Problem` response with a readable `detail`. Media type `application/json`, as declared in
/// `api/v1/openapi.yaml`.
pub(crate) fn problem(status: StatusCode, detail: impl Into<String>) -> Response {
    let body = Problem {
        kind: "about:blank",
        title: status.canonical_reason().unwrap_or("Error"),
        status: status.as_u16(),
        detail: detail.into(),
    };
    (status, Json(body)).into_response()
}
