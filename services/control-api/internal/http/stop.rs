//! `POST /v1/runs/{id}/stop`: stop a run (T064; US2, FR-004, FR-005, FR-006).
//!
//! Source: `api/v1/main.tsp` (`Runs.stop`), specs/001-tracer-bullet/data-model.md ("Run",
//! state transitions), contracts/internal-contracts.md §1 (signal `stop`, no payload).
//!
//! Order:
//! 1. Read the run as the configured owner. Unknown, foreign, or not a UUID: `404`.
//! 2. A final run changes nothing: `200` with the current run, no signal.
//! 3. Send `stop` to the workflow `run-<runId>`. If the signal fails: `500`, the run stays
//!    `running`, and the client can try again.
//! 4. Store `stopped`. From then on the ingest API accepts no chunk for the run (FR-005). The
//!    later `stopped` report of the workflow changes nothing. If the run ended in between, it
//!    keeps that state: final states never change.
//!
//! A workflow that no longer runs (never started, or closed) gets no signal; the run still
//! ends `stopped`, so it does not stay `running`.

use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};

use super::runs::RunBody;
use super::{AppState, problem};
use crate::Stopped;
use crate::store::{FinalOutcome, FinalState, StoredRun};

const NOT_FOUND_DETAIL: &str = "The run does not exist. Check the run id.";
const STOP_FAILED_DETAIL: &str =
    "The run could not be stopped because of an internal error. Try again.";

/// `POST /v1/runs/{id}/stop`. The run span comes from the router layer.
pub(crate) async fn stop(State(state): State<Arc<AppState>>, Path(id): Path<String>) -> Response {
    let owner_id = state.config.owner_id.as_str();
    let run = match state.store.get(owner_id, &id).await {
        Ok(Some(run)) => run,
        Ok(None) => return problem(StatusCode::NOT_FOUND, NOT_FOUND_DETAIL),
        Err(e) => return stop_failed(&id, "reading the run failed", &e),
    };
    if run.state.is_final() {
        return ok(run);
    }

    match state.starter.stop_run(run.id.clone()).await {
        Ok(Stopped::Signaled) => {}
        Ok(Stopped::NotRunning) => {
            tracing::warn!(run_id = %run.id, "the run has no running workflow; it ends stopped");
        }
        Err(e) => return stop_failed(&run.id, "signaling stop to RunWorkflow failed", &e),
    }

    match state
        .store
        .set_final_state(owner_id, &run.id, &FinalState::Stopped)
        .await
    {
        Ok(FinalOutcome::Changed(run)) => {
            tracing::info!(run_id = %run.id, "run stopped");
            ok(run)
        }
        Ok(FinalOutcome::Unchanged(run)) => ok(run),
        Ok(FinalOutcome::NotFound) => problem(StatusCode::NOT_FOUND, NOT_FOUND_DETAIL),
        Err(e) => stop_failed(&run.id, "storing the stopped state failed", &e),
    }
}

fn ok(run: StoredRun) -> Response {
    Json(RunBody::from(run)).into_response()
}

fn stop_failed(run_id: &str, what: &'static str, e: &dyn std::fmt::Display) -> Response {
    tracing::error!(%run_id, error = %e, "{what}");
    problem(StatusCode::INTERNAL_SERVER_ERROR, STOP_FAILED_DETAIL)
}
