//! Dependency health checks (spec 002, FR-022; T052).
//!
//! Source: specs/002-formal-verification/data-model.md ("DependencyHealth") and
//! contracts/invariant-probe.md (`GET /internal/v1/health`).
//!
//! The checks run on the probe timer ([`crate::invariants::Prober`]); the endpoint returns the
//! last result and runs no check itself.
//!
//! | `name`     | Check                                                                     |
//! |------------|---------------------------------------------------------------------------|
//! | `database` | `SELECT 1` within [`CHECK_TIMEOUT`]                                       |
//! | `temporal` | describe the Temporal namespace within [`CHECK_TIMEOUT`]                   |
//! | `worker`   | describe the run task queue: at least one poller, else `unreachable`       |
//!
//! agent-runtime has no HTTP listener: control-api reports it through the pollers of the run task
//! queue (`worker`). Readiness and liveness stay on the TCP socket probes: a slow dependency is a
//! signal, not an outage.

use std::future::Future;
use std::pin::Pin;
use std::time::Duration;

use serde::Serialize;

/// Upper bound of one dependency check.
pub const CHECK_TIMEOUT: Duration = Duration::from_secs(1);
/// Dependencies of control-api, in the fixed response order.
pub const DEPENDENCIES: [&str; 3] = ["database", "temporal", "worker"];

/// Result of one dependency check (data-model.md `DependencyHealth.status`). No other value.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum DependencyStatus {
    Ok,
    /// The dependency answered with an error, refused the connection, or has no poller.
    Unreachable,
    /// No answer within [`CHECK_TIMEOUT`].
    Timeout,
    /// The last check is older than 3 probe intervals (the timer does not run).
    Stale,
}

/// Boxed future of one Temporal-side check.
pub type HealthFuture<'a> = Pin<Box<dyn Future<Output = DependencyStatus> + Send + 'a>>;

/// The Temporal side of the health check. [`crate::temporal::TemporalHealthCheck`] implements it
/// in production; tests use a fake. Each call is bounded by [`CHECK_TIMEOUT`].
pub trait TemporalHealth: Send + Sync + 'static {
    /// Describe call on the Temporal namespace.
    fn temporal(&self) -> HealthFuture<'_>;
    /// Describe call on the run task queue: `Ok` only if at least one poller is seen.
    fn worker(&self) -> HealthFuture<'_>;
}

/// `SELECT 1` on the pool within [`CHECK_TIMEOUT`].
pub(crate) async fn check_database(pool: &sqlx::PgPool) -> DependencyStatus {
    let ping = sqlx::query_file!("queries/health/ping.sql").fetch_one(pool);
    match tokio::time::timeout(CHECK_TIMEOUT, ping).await {
        Ok(Ok(_)) => DependencyStatus::Ok,
        Ok(Err(e)) => status_of_error(&e),
        Err(_) => DependencyStatus::Timeout,
    }
}

/// `57014` (statement canceled by the timeout) is a timeout; every other error is unreachable.
pub(crate) fn status_of_error(e: &sqlx::Error) -> DependencyStatus {
    match e {
        sqlx::Error::Database(db) if db.code().as_deref() == Some("57014") => {
            DependencyStatus::Timeout
        }
        _ => DependencyStatus::Unreachable,
    }
}

/// One dependency of the response.
#[derive(Debug, Serialize)]
pub(crate) struct Dependency {
    pub name: &'static str,
    pub status: DependencyStatus,
}

/// Body of `GET /internal/v1/health`. `checkedAt` is `null` before the first check.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct HealthBody {
    pub service: &'static str,
    pub checked_at: Option<String>,
    pub dependencies: Vec<Dependency>,
}

impl HealthBody {
    /// Each dependency `stale`: no check yet, or the last one is older than 3 intervals.
    pub fn stale(service: &'static str, checked_at: Option<String>) -> Self {
        Self {
            service,
            checked_at,
            dependencies: DEPENDENCIES
                .iter()
                .map(|name| Dependency {
                    name,
                    status: DependencyStatus::Stale,
                })
                .collect(),
        }
    }

    /// True if each dependency is `ok`.
    pub fn all_ok(&self) -> bool {
        self.dependencies
            .iter()
            .all(|d| d.status == DependencyStatus::Ok)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn statuses_serialize_to_the_contract_values() {
        let values: Vec<String> = [
            DependencyStatus::Ok,
            DependencyStatus::Unreachable,
            DependencyStatus::Timeout,
            DependencyStatus::Stale,
        ]
        .iter()
        .map(|s| serde_json::to_string(s).expect("json"))
        .collect();
        assert_eq!(
            values,
            ["\"ok\"", "\"unreachable\"", "\"timeout\"", "\"stale\""]
        );
    }

    #[test]
    fn a_closed_pool_is_unreachable() {
        assert_eq!(
            status_of_error(&sqlx::Error::PoolClosed),
            DependencyStatus::Unreachable
        );
    }
}
