//! `GET /v1/runs`: list runs, newest first (T070; US3, FR-007a).
//!
//! Source: `api/v1/main.tsp` (`Runs.list`, `RunPage`, `RunSummary`), data-model.md ("Run": the
//! id is a UUID v7, so "newest first" is a sort by id).
//!
//! - The list runs as the configured owner: row-level security hides other owners' runs.
//! - Keyset paging: `nextCursor` is the id of the last run of the page, set only if older runs
//!   follow. The next page holds the runs older than it, so a new run does not shift it.
//! - `limit` defaults to, and is capped at, the configured maximum page size.
//! - A `limit` below 1, above the int32 range, or not a whole number, or a `cursor` that is not a run id: `400`
//!   Problem, as declared in the contract.
//! - The store fails: `500` Problem, as declared in the contract.

use std::sync::Arc;

use axum::Json;
use axum::extract::rejection::QueryRejection;
use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Serialize};

use super::{AppState, problem};
use crate::store::{ListedRun, RunList, is_uuid};

const LIST_FAILED_DETAIL: &str =
    "The runs could not be listed because of an internal error. Try again later.";
const BAD_CURSOR_DETAIL: &str = "The query parameter \"cursor\" is not valid. \
     Send the nextCursor of the previous page, or no cursor for the first page.";

/// Query of `GET /v1/runs`.
#[derive(Debug, Deserialize)]
pub(crate) struct ListQuery {
    cursor: Option<String>,
    limit: Option<i64>,
}

/// Response body `RunPage`. `nextCursor` is left out on the last page.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct RunPage {
    items: Vec<RunSummary>,
    #[serde(skip_serializing_if = "Option::is_none")]
    next_cursor: Option<String>,
}

/// `RunSummary`.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct RunSummary {
    id: String,
    state: &'static str,
    created_at: String,
}

impl From<ListedRun> for RunSummary {
    fn from(run: ListedRun) -> Self {
        Self {
            id: run.id,
            state: run.state.as_str(),
            created_at: run.created_at,
        }
    }
}

impl From<RunList> for RunPage {
    fn from(list: RunList) -> Self {
        Self {
            items: list.runs.into_iter().map(RunSummary::from).collect(),
            next_cursor: list.next_cursor,
        }
    }
}

/// `GET /v1/runs`.
pub(crate) async fn list(
    State(state): State<Arc<AppState>>,
    query: Result<Query<ListQuery>, QueryRejection>,
) -> Response {
    let ListQuery { cursor, limit } = match query {
        Ok(Query(q)) => q,
        Err(rejection) => {
            return problem(
                StatusCode::BAD_REQUEST,
                format!(
                    "The query parameter \"limit\" must be a whole number: {}",
                    rejection.body_text()
                ),
            );
        }
    };
    let max = state.config.max_page_size;
    let limit = match limit {
        None => max,
        // The contract declares an int32: a larger whole number is not valid.
        Some(n) if n > i64::from(i32::MAX) => {
            return problem(
                StatusCode::BAD_REQUEST,
                "The query parameter \"limit\" must be 2147483647 or less.",
            );
        }
        Some(n) if n >= 1 => u32::try_from(n).unwrap_or(u32::MAX).min(max),
        Some(_) => {
            return problem(
                StatusCode::BAD_REQUEST,
                "The query parameter \"limit\" must be 1 or more.",
            );
        }
    };
    if cursor.as_deref().is_some_and(|c| !is_uuid(c)) {
        return problem(StatusCode::BAD_REQUEST, BAD_CURSOR_DETAIL);
    }
    match state
        .store
        .list_newest(&state.config.owner_id, cursor.as_deref(), limit)
        .await
    {
        Ok(list) => Json(RunPage::from(list)).into_response(),
        Err(e) => {
            tracing::error!(error = %e, "listing the runs failed");
            problem(StatusCode::INTERNAL_SERVER_ERROR, LIST_FAILED_DETAIL)
        }
    }
}
