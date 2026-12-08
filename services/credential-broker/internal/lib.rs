//! credential-broker library.
//!
//! Test-first stub (T027). Behaviour comes with T030 (token API), T031 (model proxy) and
//! T032 (startup). Contract: `api/v1/README.md`.

use std::time::Duration;

/// How the delegated credential is sent upstream (data-model.md, "Delegated credential").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CredentialKind {
    /// Set `x-api-key: <credential>`.
    ApiKey,
    /// Remove `x-api-key` and `authorization`; set `Authorization: Bearer <credential>`.
    SubscriptionToken,
}

/// Broker settings (constitution VIII: all from configuration). No `Debug`: holds the credential.
#[derive(Clone)]
pub struct BrokerConfig {
    /// Upstream base URL, e.g. `https://api.anthropic.com`. The request path and query are appended.
    pub upstream_base_url: String,
    /// The real credential, loaded from the mounted Secret.
    pub credential: String,
    pub credential_kind: CredentialKind,
    /// Run token lifetime.
    pub token_ttl: Duration,
    /// Maximum proxied requests per run token.
    pub request_limit: u32,
}

/// Builds the broker router: token API (`/internal/v1/run-tokens`) and model proxy (fallback).
/// `pool` connects as `credential_broker_runtime`.
pub fn app(config: BrokerConfig, pool: sqlx::PgPool) -> axum::Router {
    let _ = (config, pool);
    todo!("T030 (token API) and T031 (model proxy)")
}
