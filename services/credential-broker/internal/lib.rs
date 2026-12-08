//! credential-broker library.
//!
//! Token API (T030), model proxy (T031) and startup configuration (T032, `config`) are in place.
//! Contract: `api/v1/README.md`.
//!
//! Queries live in `queries/**/*.sql` and are checked at compile time (`sqlx::query_file!`).
//! Builds use the offline data in `.sqlx/` (`SQLX_OFFLINE=true`, or no `DATABASE_URL`). After a
//! change to a query or a migration: apply the migrations to a scratch PostgreSQL, set
//! `DATABASE_URL`, and run `cargo sqlx prepare` in this directory; commit `.sqlx/`.

pub mod config;
mod proxy;
mod tokens;

use std::time::Duration;

use axum::Router;
use axum::routing::{delete, post};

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
///
/// Every other method and path is the model proxy (fallback).
pub fn app(config: BrokerConfig, pool: sqlx::PgPool) -> Router {
    let proxy = Router::new()
        .fallback(proxy::handle)
        .with_state(proxy::ProxyState::new(config.clone(), pool.clone()));
    let state = tokens::TokenState {
        pool,
        token_ttl: config.token_ttl,
        request_limit: config.request_limit,
    };
    Router::new()
        .route("/internal/v1/run-tokens", post(tokens::issue))
        .route("/internal/v1/run-tokens/{run_id}", delete(tokens::revoke))
        .with_state(state)
        .fallback_service(proxy)
}
