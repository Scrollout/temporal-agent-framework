//! Run token API (T030): issue and revoke. Contract: `api/v1/README.md`, "Token API".
//!
//! Only the SHA-256 hash of a token is stored (research.md R10: hash over the UTF-8 bytes of the
//! full token, `rtk_` included). The token appears only in the `201` body. It is never logged.
//! Queries live in `queries/tokens/*.sql` (constitution VIII).
//!
//! Re-issue: if the run has an active token, the issue call revokes it and stores a new one in
//! one transaction. A retried `issueRunToken` activity therefore succeeds.
//!
//! Telemetry (T204, FR-016): issue and revoke of a valid `runId` run inside the run span
//! (`telemetry::run_span`) and log their outcome. Each call adds 1 to the counter
//! `credential_broker.token_operations` with two fixed attributes: `operation` (`issue`,
//! `revoke`) and `outcome` (`ok`, `invalid`, `conflict`, `error`). No run id, token or path in
//! attributes (ADR-0018).

use std::time::Duration;

use axum::Json;
use axum::extract::{Path, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use rand::TryRngCore;
use rand::rngs::OsRng;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use sqlx::PgPool;
use telemetry::{Counter, RedactingMeter};
use tracing::Instrument;

/// Prefix of run tokens. Telemetry redaction matches it.
const TOKEN_PREFIX: &str = "rtk_";
/// Random bytes per token: 32 bytes = 256 bits → 43 base64url characters.
const TOKEN_BYTES: usize = 32;
/// Longest accepted `runId`.
const MAX_RUN_ID_LEN: usize = 256;

/// Metric name (T204). Attributes: `operation` and `outcome`, fixed values only.
pub(crate) const METRIC_TOKEN_OPERATIONS: &str = "credential_broker.token_operations";

/// Instruments of the token API. Cheap to clone.
#[derive(Clone)]
pub(crate) struct TokenMetrics {
    operations: Counter,
}

impl TokenMetrics {
    pub(crate) fn new(meter: &RedactingMeter) -> Self {
        Self {
            operations: meter.counter(METRIC_TOKEN_OPERATIONS),
        }
    }

    /// Counts one token API call by `operation` and `outcome`.
    fn operation(&self, operation: &'static str, outcome: &'static str) {
        self.operations.add(
            1,
            &[
                opentelemetry::KeyValue::new("operation", operation),
                opentelemetry::KeyValue::new("outcome", outcome),
            ],
        );
    }
}

/// State of the token routes.
#[derive(Clone)]
pub(crate) struct TokenState {
    pub pool: PgPool,
    pub token_ttl: Duration,
    pub request_limit: u32,
    pub metrics: TokenMetrics,
}

/// Creates a token string: `rtk_` + base64url (no padding) of 32 CSPRNG bytes.
fn generate_token() -> Result<String, <OsRng as TryRngCore>::Error> {
    let mut bytes = [0u8; TOKEN_BYTES];
    OsRng.try_fill_bytes(&mut bytes)?;
    Ok(format!("{TOKEN_PREFIX}{}", URL_SAFE_NO_PAD.encode(bytes)))
}

/// SHA-256 over the UTF-8 bytes of the full token.
pub(crate) fn hash_token(token: &str) -> [u8; 32] {
    Sha256::digest(token.as_bytes()).into()
}

#[derive(Deserialize)]
pub(crate) struct IssueRequest {
    #[serde(rename = "runId")]
    run_id: String,
}

#[derive(Serialize)]
struct IssueResponse {
    token: String,
    #[serde(rename = "expiresAt")]
    expires_at: String,
}

/// Problem body (RFC 9457 shape). Never holds a token, credential or SQL error text.
fn problem(status: StatusCode, title: &str) -> Response {
    let body = serde_json::json!({ "title": title, "status": status.as_u16() });
    (
        status,
        [(header::CONTENT_TYPE, "application/problem+json")],
        body.to_string(),
    )
        .into_response()
}

fn run_id_is_valid(run_id: &str) -> bool {
    !run_id.trim().is_empty() && run_id.len() <= MAX_RUN_ID_LEN
}

/// `POST /internal/v1/run-tokens` body `{ runId }` → `201 { token, expiresAt }`.
pub(crate) async fn issue(
    State(state): State<TokenState>,
    body: Result<Json<IssueRequest>, axum::extract::rejection::JsonRejection>,
) -> Response {
    const OP: &str = "issue";
    let Ok(Json(request)) = body else {
        state.metrics.operation(OP, "invalid");
        tracing::info!(operation = OP, outcome = "invalid", "run token not issued");
        return problem(StatusCode::BAD_REQUEST, "Invalid request body");
    };
    if !run_id_is_valid(&request.run_id) {
        state.metrics.operation(OP, "invalid");
        tracing::info!(operation = OP, outcome = "invalid", "run token not issued");
        return problem(StatusCode::BAD_REQUEST, "Invalid runId");
    }
    let span = telemetry::run_span(&request.run_id);
    issue_for_run(state, request.run_id).instrument(span).await
}

/// Issue for a valid `run_id`, inside its run span.
async fn issue_for_run(state: TokenState, run_id: String) -> Response {
    const OP: &str = "issue";
    let Ok(token) = generate_token() else {
        state.metrics.operation(OP, "error");
        tracing::error!(
            operation = OP,
            outcome = "error",
            "run token generation failed"
        );
        return problem(StatusCode::INTERNAL_SERVER_ERROR, "Internal error");
    };
    match store(&state, &run_id, &token).await {
        Ok(expires_at) => {
            state.metrics.operation(OP, "ok");
            tracing::info!(operation = OP, outcome = "ok", "run token issued");
            (
                StatusCode::CREATED,
                Json(IssueResponse { token, expires_at }),
            )
                .into_response()
        }
        Err(sqlx::Error::Database(e)) if e.is_unique_violation() => {
            // A concurrent issue for the same run won the race.
            state.metrics.operation(OP, "conflict");
            tracing::warn!(
                operation = OP,
                outcome = "conflict",
                "concurrent run token issue"
            );
            problem(StatusCode::CONFLICT, "Concurrent issue for this run")
        }
        Err(_) => {
            state.metrics.operation(OP, "error");
            tracing::error!(
                operation = OP,
                outcome = "error",
                "storing the run token failed"
            );
            problem(StatusCode::INTERNAL_SERVER_ERROR, "Internal error")
        }
    }
}

/// Revokes the active token of the run, then stores the hash of `token`: one transaction.
async fn store(state: &TokenState, run_id: &str, token: &str) -> Result<String, sqlx::Error> {
    let hash = hash_token(token);
    let mut tx = state.pool.begin().await?;
    sqlx::query_file!("queries/tokens/revoke_active.sql", run_id)
        .execute(&mut *tx)
        .await?;
    let row = sqlx::query_file!(
        "queries/tokens/insert.sql",
        &hash[..],
        run_id,
        state.token_ttl.as_secs_f64(),
        i32::try_from(state.request_limit).unwrap_or(i32::MAX),
    )
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(row.expires_at)
}

/// `DELETE /internal/v1/run-tokens/{runId}` → `204`, also if no active token exists.
pub(crate) async fn revoke(
    State(state): State<TokenState>,
    Path(run_id): Path<String>,
) -> Response {
    const OP: &str = "revoke";
    if !run_id_is_valid(&run_id) {
        state.metrics.operation(OP, "invalid");
        tracing::info!(operation = OP, outcome = "invalid", "run token not revoked");
        return problem(StatusCode::BAD_REQUEST, "Invalid runId");
    }
    let span = telemetry::run_span(&run_id);
    async move {
        match sqlx::query_file!("queries/tokens/revoke_active.sql", run_id)
            .execute(&state.pool)
            .await
        {
            Ok(_) => {
                state.metrics.operation(OP, "ok");
                tracing::info!(operation = OP, outcome = "ok", "run token revoked");
                StatusCode::NO_CONTENT.into_response()
            }
            Err(_) => {
                state.metrics.operation(OP, "error");
                tracing::error!(
                    operation = OP,
                    outcome = "error",
                    "revoking the run token failed"
                );
                problem(StatusCode::INTERNAL_SERVER_ERROR, "Internal error")
            }
        }
    }
    .instrument(span)
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_has_prefix_length_and_alphabet() {
        let token = generate_token().expect("token");
        assert!(token.starts_with("rtk_"));
        assert!(token.len() >= 32);
        assert!(
            token[4..]
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        );
        assert_ne!(token, generate_token().expect("token"));
    }

    #[test]
    fn hash_is_sha256_of_the_full_token() {
        // SHA-256 of "rtk_a".
        let hash = hash_token("rtk_a");
        assert_eq!(hash.len(), 32);
        assert_eq!(hash, <[u8; 32]>::from(Sha256::digest(b"rtk_a")));
    }

    #[test]
    fn run_id_rules() {
        assert!(run_id_is_valid("run-1"));
        assert!(!run_id_is_valid(""));
        assert!(!run_id_is_valid("  "));
        assert!(!run_id_is_valid(&"a".repeat(MAX_RUN_ID_LEN + 1)));
    }
}
