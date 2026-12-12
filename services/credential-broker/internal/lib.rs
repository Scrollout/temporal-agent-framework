//! credential-broker library.
//!
//! Token API (T030), model proxy (T031) and startup configuration (T032, `config`) are in place.
//! The token API and the model proxy have separate listeners (T188, [`BrokerApps`]).
//! Contract: `api/v1/README.md`.
//!
//! Queries live in `queries/**/*.sql` and are checked at compile time (`sqlx::query_file!`).
//! Builds use the offline data in `.sqlx/` (`SQLX_OFFLINE=true`, or no `DATABASE_URL`). After a
//! change to a query or a migration: apply the migrations to a scratch PostgreSQL, set
//! `DATABASE_URL`, and run `cargo sqlx prepare` in this directory; commit `.sqlx/`.

pub mod config;
pub mod health;
pub mod invariants;
mod proxy;
pub mod sweep;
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

/// The two broker routers. Each runs on its own listener (T188, constitution I and IV):
/// sandboxes reach only the model proxy port; the token API port admits agent-runtime only
/// (network policy `credential-broker`).
pub struct BrokerApps {
    /// Token API (`/internal/v1/run-tokens`). Every other path is `404`; it never proxies.
    pub token_api: Router,
    /// Model proxy: every method and path. It never serves the token API.
    pub proxy: Router,
}

impl BrokerApps {
    /// Adds `GET /internal/v1/invariants` and `GET /internal/v1/health` (spec 002, FR-022) to the
    /// token API router only. The model proxy router, the one port sandboxes reach, never serves
    /// them.
    pub fn with_probes(self, probes: std::sync::Arc<invariants::Probes>) -> Self {
        Self {
            token_api: self.token_api.merge(invariants::router(probes)),
            proxy: self.proxy,
        }
    }
}

/// Builds the broker routers. `pool` connects as `credential_broker_runtime`.
pub fn app(config: BrokerConfig, pool: sqlx::PgPool) -> BrokerApps {
    app_with_meter(config, pool, telemetry::meter(METER_NAME))
}

/// Meter name of the broker's metrics (T099, T204). Metric names are in `proxy` and `tokens`.
const METER_NAME: &str = "credential-broker";

/// Like [`app`], with the meter that receives the proxy and token API metrics. Tests pass a meter
/// backed by an in-memory exporter.
pub fn app_with_meter(
    config: BrokerConfig,
    pool: sqlx::PgPool,
    meter: telemetry::RedactingMeter,
) -> BrokerApps {
    let proxy = Router::new()
        .fallback(proxy::handle)
        .with_state(proxy::ProxyState::new(config.clone(), pool.clone(), &meter));
    let state = tokens::TokenState {
        pool,
        token_ttl: config.token_ttl,
        request_limit: config.request_limit,
        metrics: tokens::TokenMetrics::new(&meter),
    };
    let token_api = Router::new()
        .route("/internal/v1/run-tokens", post(tokens::issue))
        .route("/internal/v1/run-tokens/{run_id}", delete(tokens::revoke))
        .with_state(state);
    BrokerApps { token_api, proxy }
}
