//! Ingest API (T053; FR-003, FR-005, FR-006): `POST /internal/v1/runs/{id}/chunks` and
//! `POST /internal/v1/runs/{id}/state`. Caller: agent-runtime, on the internal network only.
//! The `state` answer carries the stored final state (T125): agent-runtime ends the workflow
//! with it, so the workflow result matches what users see.
//!
//! Source: `api/v1/internal.md` §2 (copy of contracts/internal-contracts.md §2), data-model.md
//! ("Run", "OutputChunk", "Data ownership and access control").
//!
//! Order of checks, the same for both endpoints:
//! 1. `Authorization: Bearer <ingest_token>` → else `401`. Nothing else is read before.
//! 2. `X-Owner-Id` present and not blank → else `400`.
//! 3. Body valid → else `400`.
//! 4. The store runs with `app.owner_id` set to `X-Owner-Id`: row-level security hides runs of
//!    other owners, so a foreign run gives `404`, the same as an unknown run.

use std::sync::Arc;

use axum::Json;
use axum::extract::rejection::JsonRejection;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Serialize};

use super::{AppState, problem};
use crate::store::{AppendOutcome, FinalOutcome, FinalState, StoreError, StoredRun};

/// Header that names the run's owner (from the workflow input).
pub(crate) const OWNER_HEADER: &str = "x-owner-id";

const NOT_FOUND_DETAIL: &str =
    "The run does not exist for this owner. Check the run id and X-Owner-Id.";
const UNAUTHORIZED_DETAIL: &str = "The ingest credential is missing or not valid.";
const OWNER_DETAIL: &str = "The header X-Owner-Id is missing or empty. Send the run's owner.";
const ENDED_DETAIL: &str = "The run has ended. Output is not accepted after a final state.";
const INTERNAL_DETAIL: &str =
    "The request could not be stored because of an internal error. Try again later.";

/// Request body of `chunks`.
#[derive(Debug, Deserialize)]
pub(crate) struct ChunksBody {
    items: Vec<ChunkItem>,
}

#[derive(Debug, Deserialize)]
struct ChunkItem {
    seq: i64,
    text: String,
}

/// Request body of `state`.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct StateBody {
    state: String,
    failure_reason: Option<String>,
}

/// Answer of `state` (T125): the final state that control-api holds. It differs from the
/// request if the run ended before (e.g. a user stop stored `stopped` first).
#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct StoredStateBody {
    state: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    failure_reason: Option<String>,
}

impl From<StoredRun> for StoredStateBody {
    fn from(run: StoredRun) -> Self {
        Self {
            state: run.state.as_str(),
            failure_reason: run.failure_reason,
        }
    }
}

/// `POST /internal/v1/runs/{id}/chunks` → `204`; duplicate seqs are ignored; `409` after a
/// final state.
pub(crate) async fn chunks(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    headers: HeaderMap,
    body: Result<Json<ChunksBody>, JsonRejection>,
) -> Response {
    let owner_id = match caller_owner(&state, &headers) {
        Ok(owner_id) => owner_id,
        Err(response) => return response,
    };
    let Json(ChunksBody { items }) = match body {
        Ok(body) => body,
        Err(rejection) => {
            return problem(
                StatusCode::BAD_REQUEST,
                format!(
                    "The request body must be JSON {{\"items\": [{{\"seq\", \"text\"}}]}}: {}",
                    rejection.body_text()
                ),
            );
        }
    };
    let items: Vec<(i64, String)> = items.into_iter().map(|i| (i.seq, i.text)).collect();
    match state.store.append_chunks(owner_id, &id, &items).await {
        Ok(AppendOutcome::Appended { .. }) => StatusCode::NO_CONTENT.into_response(),
        Ok(AppendOutcome::Ended) => problem(StatusCode::CONFLICT, ENDED_DETAIL),
        Ok(AppendOutcome::NotFound) => problem(StatusCode::NOT_FOUND, NOT_FOUND_DETAIL),
        Err(StoreError::InvalidSeq(seq)) => problem(
            StatusCode::BAD_REQUEST,
            format!("The chunk seq {seq} is not valid. A seq starts at 1."),
        ),
        Err(e) => internal_error(&id, "storing chunks failed", &e),
    }
}

/// `POST /internal/v1/runs/{id}/state` → `200 { state, failureReason? }`: the stored final
/// state. A final state is written once; later calls change nothing and get the stored state.
pub(crate) async fn state(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    headers: HeaderMap,
    body: Result<Json<StateBody>, JsonRejection>,
) -> Response {
    let owner_id = match caller_owner(&state, &headers) {
        Ok(owner_id) => owner_id,
        Err(response) => return response,
    };
    let final_state = match body {
        Ok(Json(body)) => match parse_final_state(body) {
            Ok(final_state) => final_state,
            Err(detail) => return problem(StatusCode::BAD_REQUEST, detail),
        },
        Err(rejection) => {
            return problem(
                StatusCode::BAD_REQUEST,
                format!(
                    "The request body must be JSON {{\"state\", \"failureReason\"?}}: {}",
                    rejection.body_text()
                ),
            );
        }
    };
    match state
        .store
        .set_final_state(owner_id, &id, &final_state)
        .await
    {
        Ok(FinalOutcome::Changed(run)) => {
            tracing::info!(run_id = %run.id, state = %run.state, "run ended");
            Json(StoredStateBody::from(run)).into_response()
        }
        Ok(FinalOutcome::Unchanged(run)) => Json(StoredStateBody::from(run)).into_response(),
        Ok(FinalOutcome::NotFound) => problem(StatusCode::NOT_FOUND, NOT_FOUND_DETAIL),
        Err(e) => internal_error(&id, "storing the final state failed", &e),
    }
}

/// Checks the service credential, then returns the `X-Owner-Id` value.
fn caller_owner<'h>(state: &AppState, headers: &'h HeaderMap) -> Result<&'h str, Response> {
    if !authorized(&state.config.ingest_token, headers) {
        return Err(problem(StatusCode::UNAUTHORIZED, UNAUTHORIZED_DETAIL));
    }
    headers
        .get(OWNER_HEADER)
        .and_then(|v| v.to_str().ok())
        .filter(|v| !v.trim().is_empty())
        .ok_or_else(|| problem(StatusCode::BAD_REQUEST, OWNER_DETAIL))
}

/// True if `Authorization` is `Bearer <expected>`. An empty `expected` accepts nothing.
fn authorized(expected: &str, headers: &HeaderMap) -> bool {
    let Some(token) = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
    else {
        return false;
    };
    !expected.is_empty() && constant_time_eq(token.as_bytes(), expected.as_bytes())
}

/// Compares in time that depends only on the lengths, not on where the bytes differ.
fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// Accepts only final states. `failureReason` is allowed only with `failed`; a blank reason
/// counts as none.
fn parse_final_state(body: StateBody) -> Result<FinalState, String> {
    let reason = body.failure_reason.filter(|r| !r.trim().is_empty());
    match (body.state.as_str(), reason) {
        ("completed", None) => Ok(FinalState::Completed),
        ("stopped", None) => Ok(FinalState::Stopped),
        ("failed", reason) => Ok(FinalState::Failed { reason }),
        ("completed" | "stopped", Some(_)) => {
            Err("failureReason is allowed only with the state \"failed\".".to_owned())
        }
        (other, _) => Err(format!(
            "The state {other:?} is not a final state. Send completed, stopped, or failed."
        )),
    }
}

fn internal_error(run_id: &str, what: &'static str, e: &StoreError) -> Response {
    tracing::error!(%run_id, error = %e, "{what}");
    problem(StatusCode::INTERNAL_SERVER_ERROR, INTERNAL_DETAIL)
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::HeaderValue;

    fn with_auth(value: &str) -> HeaderMap {
        let mut headers = HeaderMap::new();
        headers.insert(
            header::AUTHORIZATION,
            HeaderValue::from_str(value).expect("header"),
        );
        headers
    }

    #[test]
    fn only_the_configured_bearer_token_passes() {
        assert!(authorized("secret", &with_auth("Bearer secret")));
        assert!(!authorized("secret", &with_auth("Bearer secreT")));
        assert!(!authorized("secret", &with_auth("Bearer secret2")));
        assert!(!authorized("secret", &with_auth("Basic secret")));
        assert!(!authorized("secret", &with_auth("secret")));
        assert!(!authorized("secret", &HeaderMap::new()));
    }

    #[test]
    fn an_empty_configured_token_accepts_nothing() {
        assert!(!authorized("", &with_auth("Bearer ")));
    }

    fn body(state: &str, reason: Option<&str>) -> StateBody {
        StateBody {
            state: state.to_owned(),
            failure_reason: reason.map(str::to_owned),
        }
    }

    #[test]
    fn final_states_parse() {
        assert_eq!(
            parse_final_state(body("completed", None)),
            Ok(FinalState::Completed)
        );
        assert_eq!(
            parse_final_state(body("stopped", Some(" "))),
            Ok(FinalState::Stopped)
        );
        assert_eq!(
            parse_final_state(body("failed", Some("Renew it."))),
            Ok(FinalState::Failed {
                reason: Some("Renew it.".into())
            })
        );
        assert_eq!(
            parse_final_state(body("failed", None)),
            Ok(FinalState::Failed { reason: None })
        );
    }

    #[test]
    fn other_states_and_misplaced_reasons_are_rejected() {
        for (state, reason) in [
            ("running", None),
            ("Completed", None),
            ("", None),
            ("completed", Some("x")),
            ("stopped", Some("x")),
        ] {
            assert!(parse_final_state(body(state, reason)).is_err(), "{state}");
        }
    }
}
