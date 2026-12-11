//! `POST /v1/runs`: start a run (T051; FR-001, FR-002, FR-007b).
//!
//! Source: `api/v1/main.tsp` (`Runs.start`), specs/001-tracer-bullet/data-model.md ("Run"),
//! contracts/internal-contracts.md §1 (`RunWorkflow` input).
//!
//! Order: validate the prompt, store the run in state `running` (the store enforces the
//! configured maximum of running runs), then start `RunWorkflow`.
//!
//! Start errors (T203; SC-001, Constitution II):
//! - Definite rejection ([`StartError::Rejected`]): no workflow exists. The run ends `failed`
//!   with a readable reason, and the response (`201`) carries that run.
//! - Unknown outcome ([`StartError::Unknown`], e.g. a timeout): the workflow may have started.
//!   The run stays `running` (`201`). The reconciler (`crate::reconcile`) later starts the
//!   workflow (idempotent ID) or describes it, so the run always reaches a final state.

use std::sync::Arc;

use axum::Json;
use axum::extract::State;
use axum::extract::rejection::JsonRejection;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Serialize};
use tracing::Instrument;

use super::{AppState, problem};
use crate::store::{FinalOutcome, FinalState, StartOutcome, StoredRun};
use crate::{RunWorkflowInput, StartError};

/// Failure reason of a run whose workflow start was rejected. Readable; holds no internal
/// detail.
pub(crate) const START_FAILED_REASON: &str =
    "The run could not start because the workflow service did not accept it. Start a new run.";

/// Request body `StartRun`.
#[derive(Debug, Deserialize)]
pub(crate) struct StartRun {
    prompt: String,
}

/// Response body `Run`. Absent optional fields are left out, not sent as `null`.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RunBody {
    id: String,
    prompt: String,
    state: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    failure_reason: Option<String>,
    created_at: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    ended_at: Option<String>,
}

impl From<StoredRun> for RunBody {
    fn from(run: StoredRun) -> Self {
        Self {
            id: run.id,
            prompt: run.prompt,
            state: run.state.as_str(),
            failure_reason: run.failure_reason,
            created_at: run.created_at,
            ended_at: run.ended_at,
        }
    }
}

/// Checks the prompt (data-model.md Run.prompt): not empty after trimming, and at most
/// `max_chars` Unicode scalar values. Returns a readable reason if the prompt is not valid.
pub(crate) fn validate_prompt(prompt: &str, max_chars: usize) -> Result<(), String> {
    if prompt.trim().is_empty() {
        return Err("The prompt is empty. Enter a prompt.".to_owned());
    }
    // PostgreSQL text cannot hold NUL; without this check the insert fails with a 500.
    if prompt.contains('\0') {
        return Err("The prompt contains a NUL character. Remove it.".to_owned());
    }
    let chars = prompt.chars().count();
    if chars > max_chars {
        return Err(format!(
            "The prompt has {chars} characters. The maximum is {max_chars}. Shorten the prompt."
        ));
    }
    Ok(())
}

/// `POST /v1/runs`.
pub(crate) async fn start(
    State(state): State<Arc<AppState>>,
    body: Result<Json<StartRun>, JsonRejection>,
) -> Response {
    let Json(StartRun { prompt }) = match body {
        Ok(body) => body,
        Err(rejection) => {
            return problem(
                StatusCode::BAD_REQUEST,
                format!(
                    "The request body must be JSON with a text field \"prompt\": {}",
                    rejection.body_text()
                ),
            );
        }
    };
    if let Err(detail) = validate_prompt(&prompt, state.config.max_prompt_chars) {
        return problem(StatusCode::BAD_REQUEST, detail);
    }

    let id = uuid::Uuid::now_v7().to_string();
    start_run(&state, id.clone(), prompt)
        .instrument(telemetry::run_span(&id))
        .await
}

/// Stores the run and starts its workflow. Runs inside the span of the new run.
async fn start_run(state: &AppState, id: String, prompt: String) -> Response {
    let owner_id = state.config.owner_id.as_str();
    let run = match state
        .store
        .start(owner_id, &id, &prompt, state.config.max_running_runs)
        .await
    {
        Ok(StartOutcome::Started(run)) => {
            state.metrics.run_started();
            run
        }
        Ok(StartOutcome::LimitReached) => {
            state.metrics.start_rejected_by_limit();
            return problem(
                StatusCode::TOO_MANY_REQUESTS,
                format!(
                    "{} runs are running, the maximum. Wait until a run ends, or stop one.",
                    state.config.max_running_runs
                ),
            );
        }
        Err(e) => return internal_error(&id, "storing the run failed", &e),
    };

    let input = RunWorkflowInput {
        run_id: run.id.clone(),
        owner_id: owner_id.to_owned(),
        prompt,
    };
    match state.starter.start_run(input).await {
        Ok(_) => {}
        Err(StartError::Unknown(e)) => {
            // The workflow may exist: keep the run `running`; the reconciler resolves it.
            tracing::warn!(
                run_id = %run.id,
                error = %e,
                "RunWorkflow start outcome unknown: the run stays running for the reconciler"
            );
            return created(run);
        }
        Err(StartError::Rejected(e)) => {
            tracing::error!(run_id = %run.id, error = %e, "starting RunWorkflow was rejected");
            let failed = FinalState::Failed {
                reason: Some(START_FAILED_REASON.to_owned()),
            };
            return match state
                .store
                .set_final_state(owner_id, &run.id, &failed)
                .await
            {
                Ok(FinalOutcome::Changed(run) | FinalOutcome::Unchanged(run)) => created(run),
                Ok(FinalOutcome::NotFound) => {
                    tracing::error!(run_id = %run.id, "the started run is not found");
                    problem(
                        StatusCode::INTERNAL_SERVER_ERROR,
                        "The run could not start. Start a new run.",
                    )
                }
                Err(e) => internal_error(&run.id, "marking the run failed did not succeed", &e),
            };
        }
    }
    // Lifecycle logs at info level: each run has control-api log records in every environment
    // (FR-016), not only the debug SQL records of dev.
    tracing::info!(run_id = %run.id, "run started");
    created(run)
}

fn created(run: StoredRun) -> Response {
    (StatusCode::CREATED, Json(RunBody::from(run))).into_response()
}

fn internal_error(run_id: &str, what: &'static str, e: &dyn std::fmt::Display) -> Response {
    tracing::error!(%run_id, error = %e, "{what}");
    problem(
        StatusCode::INTERNAL_SERVER_ERROR,
        "The run could not start because of an internal error. Try again later.",
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prompt_must_not_be_blank() {
        for prompt in ["", " ", " \n\t ", "\u{3000}"] {
            assert!(validate_prompt(prompt, 10).is_err(), "{prompt:?}");
        }
        assert!(validate_prompt(" a ", 10).is_ok());
    }

    #[test]
    fn prompt_must_not_contain_nul() {
        // Found by Schemathesis: PostgreSQL text cannot hold NUL, so the insert gave a 500.
        assert!(validate_prompt("a\0b", 10).is_err());
    }

    #[test]
    fn prompt_length_counts_characters_not_bytes() {
        assert!(validate_prompt(&"é".repeat(10), 10).is_ok());
        assert!(validate_prompt(&"é".repeat(11), 10).is_err());
        assert!(validate_prompt(&"a".repeat(11), 10).is_err());
    }

    #[test]
    fn run_body_leaves_out_absent_fields() {
        let body = RunBody::from(StoredRun {
            id: "0193a5b2-7c00-7000-8000-000000000001".into(),
            owner_id: "o".into(),
            prompt: "p".into(),
            state: crate::store::RunState::Running,
            failure_reason: None,
            created_at: "2026-12-09T10:00:00.000000Z".into(),
            ended_at: None,
            last_seq: 0,
        });
        let json = serde_json::to_value(body).expect("serialize");
        assert_eq!(
            json,
            serde_json::json!({
                "id": "0193a5b2-7c00-7000-8000-000000000001",
                "prompt": "p",
                "state": "running",
                "createdAt": "2026-12-09T10:00:00.000000Z",
            })
        );
    }
}
