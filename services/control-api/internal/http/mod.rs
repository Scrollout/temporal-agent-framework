//! HTTP layer of control-api: public API (`api/v1/main.tsp`) and ingest API
//! (`api/v1/internal.md`).
//!
//! T051 adds `POST /v1/runs`; T052 the read endpoints and the event stream; T053 the ingest
//! endpoints under `/internal/v1`; T064 `POST /v1/runs/{id}/stop`; T070 `GET /v1/runs`.

use std::sync::Arc;

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use serde::Serialize;
use tracing::Instrument;

use crate::store::RunStore;
use crate::{ControlApiConfig, WorkflowStarter};

pub mod cors;
pub mod ingest;
pub mod metrics;
pub mod runs;
pub mod runs_list;
pub mod runs_read;
pub mod stop;

/// Shared state of all handlers.
pub(crate) struct AppState {
    pub config: ControlApiConfig,
    pub store: RunStore,
    pub starter: Arc<dyn WorkflowStarter>,
    pub metrics: metrics::Metrics,
}

/// Routes of the public API (`/v1`). Only this router has an edge (T190).
pub(crate) fn public_router(state: Arc<AppState>) -> axum::Router {
    axum::Router::new()
        .route("/v1/runs", post(runs::start).get(runs_list::list))
        .route("/v1/runs/{id}", get(runs_read::get))
        .route("/v1/runs/{id}/output", get(runs_read::output))
        .route("/v1/runs/{id}/events", get(runs_read::events))
        .route("/v1/runs/{id}/stop", post(stop::stop))
        .layer(axum::middleware::from_fn_with_state(
            state.clone(),
            cors::layer,
        ))
        .layer(axum::middleware::from_fn(run_span_layer))
        .with_state(state)
}

/// Routes of the ingest API (`/internal/v1`), served on their own port (T190). No CORS layer:
/// only agent-runtime calls them, never a browser.
pub(crate) fn ingest_router(state: Arc<AppState>) -> axum::Router {
    axum::Router::new()
        .route("/internal/v1/runs/{id}/chunks", post(ingest::chunks))
        .route("/internal/v1/runs/{id}/state", post(ingest::state))
        .layer(axum::middleware::from_fn(run_span_layer))
        .with_state(state)
}

/// The run ID in the path of `/v1/runs/{id}...` or `/internal/v1/runs/{id}...`.
fn run_id_of_path(path: &str) -> Option<&str> {
    let mut parts = path.split('/').filter(|p| !p.is_empty());
    while let Some(part) = parts.next() {
        if part == "runs" {
            return parts.next();
        }
    }
    None
}

/// Runs each request that names a run inside `telemetry::run_span`, so traces and logs carry
/// the run ID (FR-016). `POST /v1/runs` has no ID yet: the handler opens the span.
async fn run_span_layer(req: axum::extract::Request, next: axum::middleware::Next) -> Response {
    let run_id = run_id_of_path(req.uri().path()).map(str::to_owned);
    match run_id {
        Some(id) => next.run(req).instrument(telemetry::run_span(&id)).await,
        None => next.run(req).await,
    }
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
