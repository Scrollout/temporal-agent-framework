//! Invariant probe: the runtime form of the run store properties (spec 002, FR-022; T050).
//!
//! Source: specs/002-formal-verification/data-model.md ("InvariantProbe", "DependencyHealth")
//! and contracts/invariant-probe.md.
//!
//! - A timer ([`Prober::run`]) runs the probe at startup and then every
//!   `INVARIANT_PROBE_INTERVAL_SECONDS`. Each probe calls the read-only SQL function
//!   `invariant_violations(max_running, max_run_age_seconds)` (migration 0004) with a statement
//!   timeout of 1 s, and the dependency health checks ([`crate::health`]). The whole probe, with
//!   the wait for a pool connection, ends within 1 s ([`PROBE_DEADLINE`]).
//! - For each property it records the gauge `control_api.invariant.violations{property}`. For
//!   each count above 0 it logs one warning with the property id and the count only.
//! - `GET /internal/v1/invariants` and `GET /internal/v1/health` return the last result. They
//!   run no query, so a call costs nothing. Both are on the internal (ingest) listener only.
//! - `503` reasons: `no_probe_yet`, `database_unavailable`, `permission_denied`, `stale` (the
//!   last success is older than 3 intervals). The body never holds a host or a role name.
//! - Readiness and liveness do not use the result: a violation is a signal, not an outage.
//! - The same code runs in each environment; no path depends on an environment name (VIII).

use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use opentelemetry::KeyValue;
use serde::Serialize;
use tokio::sync::watch;

use crate::health::{self, Dependency, DependencyStatus, HealthBody, TemporalHealth};

/// Service name in each response body.
pub const SERVICE: &str = "control-api";
/// Gauge of the counts, attribute `property` only.
pub const METRIC_INVARIANT_VIOLATIONS: &str = "control_api.invariant.violations";
/// Probe properties of control-api, in the fixed order of the function result.
pub const PROPERTIES: [&str; 4] = ["P-LIMIT-01", "P-CHUNK-01", "P-CHUNK-02", "P-REC-01"];
/// Statement timeout of one probe (data-model.md `InvariantProbe.statement_timeout`).
pub const STATEMENT_TIMEOUT: Duration = Duration::from_secs(1);
/// Upper bound of the whole probe: the wait for a pool connection, the transaction, and the query
/// (FR-022: a light check ends within 1 s; T088). A probe above it is `database_unavailable`.
pub const PROBE_DEADLINE: Duration = Duration::from_secs(1);
/// A result older than this many intervals is `stale`.
pub const STALE_AFTER_INTERVALS: u32 = 3;

/// Settings of the probe (constitution VIII: from configuration).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InvariantConfig {
    /// Time between two probes (`INVARIANT_PROBE_INTERVAL_SECONDS`).
    pub interval: Duration,
    /// A `running` run older than this is a `P-REC-01` violation (`INVARIANT_MAX_RUN_AGE_SECONDS`).
    pub max_run_age: Duration,
}

/// Why the last probe gave no counts. Fixed codes only.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProbeFailure {
    /// The database did not answer, refused the connection, or the probe timed out.
    DatabaseUnavailable,
    /// The runtime role cannot run the function (e.g. a failed migration). The service never
    /// tries a stronger role.
    PermissionDenied,
}

impl ProbeFailure {
    pub fn code(self) -> &'static str {
        match self {
            Self::DatabaseUnavailable => "database_unavailable",
            Self::PermissionDenied => "permission_denied",
        }
    }

    /// `42501` (insufficient privilege) and `42883` (no such function) mean the role cannot run
    /// the function; every other error means the database is not available.
    fn of(e: &sqlx::Error) -> Self {
        match e {
            sqlx::Error::Database(db)
                if matches!(db.code().as_deref(), Some("42501") | Some("42883")) =>
            {
                Self::PermissionDenied
            }
            _ => Self::DatabaseUnavailable,
        }
    }
}

/// A finished probe with counts.
#[derive(Debug, Clone)]
struct Success {
    at: Instant,
    checked_at: String,
    counts: Vec<(String, i64)>,
}

/// A finished health check.
#[derive(Debug, Clone)]
struct HealthResult {
    at: Instant,
    checked_at: String,
    statuses: Vec<DependencyStatus>,
}

#[derive(Debug, Default)]
struct ProbeState {
    last_success: Option<Success>,
    /// The failure of the last probe; `None` if it succeeded.
    last_failure: Option<ProbeFailure>,
    health: Option<HealthResult>,
}

/// The last probe results, shared by the timer and the endpoints.
#[derive(Debug)]
pub struct Probes {
    interval: Duration,
    state: RwLock<ProbeState>,
}

impl Probes {
    /// Empty results: both endpoints answer `503` until the first probe ends.
    pub fn new(interval: Duration) -> Self {
        Self {
            interval,
            state: RwLock::new(ProbeState::default()),
        }
    }

    pub fn interval(&self) -> Duration {
        self.interval
    }

    fn is_stale(&self, at: Instant) -> bool {
        at.elapsed() > self.interval * STALE_AFTER_INTERVALS
    }

    fn read(&self) -> std::sync::RwLockReadGuard<'_, ProbeState> {
        // A poisoned lock still holds the last complete result: the writers only assign.
        self.state.read().unwrap_or_else(|e| e.into_inner())
    }

    fn write(&self) -> std::sync::RwLockWriteGuard<'_, ProbeState> {
        self.state.write().unwrap_or_else(|e| e.into_inner())
    }
}

/// Runs the probe on a timer. Cheap to clone.
#[derive(Clone)]
pub struct Prober {
    pool: sqlx::PgPool,
    probes: Arc<Probes>,
    config: InvariantConfig,
    max_running: u32,
    temporal: Arc<dyn TemporalHealth>,
    gauge: telemetry::Gauge,
}

impl Prober {
    /// `pool` connects as `control_api_runtime`. `max_running` is the running-runs maximum
    /// (`CONTROL_API_MAX_RUNNING_RUNS`) of `P-LIMIT-01`.
    pub fn new(
        pool: sqlx::PgPool,
        probes: Arc<Probes>,
        config: InvariantConfig,
        max_running: u32,
        temporal: Arc<dyn TemporalHealth>,
        meter: &telemetry::RedactingMeter,
    ) -> Self {
        Self {
            pool,
            probes,
            config,
            max_running,
            temporal,
            gauge: meter.gauge(METRIC_INVARIANT_VIOLATIONS),
        }
    }

    /// Runs one probe and the health checks, then stores the results.
    pub async fn run_once(&self) {
        let (counts, database, temporal, worker) = tokio::join!(
            self.violations(),
            health::check_database(&self.pool),
            self.temporal.temporal(),
            self.temporal.worker(),
        );
        let at = Instant::now();
        let checked_at = utc_timestamp(SystemTime::now());
        match &counts {
            Ok(counts) => {
                for (property, count) in counts {
                    // Counts are small; f64 holds them exactly.
                    self.gauge.record(
                        *count as f64,
                        &[KeyValue::new("property", property.clone())],
                    );
                    if *count > 0 {
                        tracing::warn!(property = %property, count, "invariant violation");
                    }
                }
            }
            Err(failure) => tracing::warn!(reason = failure.code(), "invariant probe failed"),
        }
        let mut state = self.probes.write();
        match counts {
            Ok(counts) => {
                state.last_success = Some(Success {
                    at,
                    checked_at: checked_at.clone(),
                    counts,
                });
                state.last_failure = None;
            }
            Err(failure) => state.last_failure = Some(failure),
        }
        state.health = Some(HealthResult {
            at,
            checked_at,
            statuses: vec![database, temporal, worker],
        });
    }

    /// Probes at startup, then every interval, until `shutdown` turns `true`.
    pub async fn run(self, mut shutdown: watch::Receiver<bool>) {
        let mut ticks = tokio::time::interval(self.config.interval);
        ticks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tokio::select! {
                _ = ticks.tick() => {}
                _ = shutdown.wait_for(|stop| *stop) => return,
            }
            self.run_once().await;
        }
    }

    /// Calls `invariant_violations` in one read-only transaction with the statement timeout.
    async fn violations(&self) -> Result<Vec<(String, i64)>, ProbeFailure> {
        let max_running = i32::try_from(self.max_running).unwrap_or(i32::MAX);
        let max_age = i32::try_from(self.config.max_run_age.as_secs()).unwrap_or(i32::MAX);
        let timeout_ms = STATEMENT_TIMEOUT.as_millis().to_string();
        let probe = async {
            let mut tx = self.pool.begin().await?;
            sqlx::query_file!("queries/invariants/statement_timeout.sql", timeout_ms)
                .fetch_one(&mut *tx)
                .await?;
            let rows = sqlx::query_file!("queries/invariants/violations.sql", max_running, max_age)
                .fetch_all(&mut *tx)
                .await?;
            tx.rollback().await?;
            Ok::<_, sqlx::Error>(
                rows.into_iter()
                    .map(|r| (r.property_id, r.violations))
                    .collect(),
            )
        };
        match tokio::time::timeout(PROBE_DEADLINE, probe).await {
            Ok(Ok(counts)) => Ok(counts),
            Ok(Err(e)) => Err(ProbeFailure::of(&e)),
            Err(_) => Err(ProbeFailure::DatabaseUnavailable),
        }
    }
}

/// Routes of the probe endpoints. Merge them into the internal (ingest) router only.
pub fn router(probes: Arc<Probes>) -> axum::Router {
    axum::Router::new()
        .route("/internal/v1/invariants", get(invariants))
        .route("/internal/v1/health", get(health_check))
        .with_state(probes)
}

#[derive(Serialize)]
struct Violation<'a> {
    property: &'a str,
    count: i64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct InvariantsBody<'a> {
    service: &'static str,
    checked_at: &'a str,
    violations: Vec<Violation<'a>>,
}

#[derive(Serialize)]
struct Unavailable {
    service: &'static str,
    reason: &'static str,
}

fn unavailable(reason: &'static str) -> Response {
    let body = Unavailable {
        service: SERVICE,
        reason,
    };
    (StatusCode::SERVICE_UNAVAILABLE, Json(body)).into_response()
}

async fn invariants(State(probes): State<Arc<Probes>>) -> Response {
    let state = probes.read();
    if let Some(failure) = state.last_failure {
        return unavailable(failure.code());
    }
    let Some(success) = &state.last_success else {
        return unavailable("no_probe_yet");
    };
    if probes.is_stale(success.at) {
        return unavailable("stale");
    }
    let body = InvariantsBody {
        service: SERVICE,
        checked_at: &success.checked_at,
        violations: success
            .counts
            .iter()
            .map(|(property, count)| Violation {
                property,
                count: *count,
            })
            .collect(),
    };
    (StatusCode::OK, Json(body)).into_response()
}

async fn health_check(State(probes): State<Arc<Probes>>) -> Response {
    let state = probes.read();
    let body = match &state.health {
        None => HealthBody::stale(SERVICE, None),
        Some(h) if probes.is_stale(h.at) => HealthBody::stale(SERVICE, Some(h.checked_at.clone())),
        Some(h) => HealthBody {
            service: SERVICE,
            checked_at: Some(h.checked_at.clone()),
            dependencies: health::DEPENDENCIES
                .iter()
                .zip(&h.statuses)
                .map(|(name, status)| Dependency {
                    name,
                    status: *status,
                })
                .collect(),
        },
    };
    let status = if body.all_ok() {
        StatusCode::OK
    } else {
        StatusCode::SERVICE_UNAVAILABLE
    };
    (status, Json(body)).into_response()
}

/// UTC time as `YYYY-MM-DDTHH:MM:SS.ffffffZ` (microseconds), as in the contract example.
pub fn utc_timestamp(t: SystemTime) -> String {
    let since = t.duration_since(UNIX_EPOCH).unwrap_or_default();
    let secs = since.as_secs();
    let (days, rem) = ((secs / 86_400) as i64, secs % 86_400);
    // Civil date from days since 1970-01-01 (proleptic Gregorian calendar).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{:06}Z",
        rem / 3_600,
        rem % 3_600 / 60,
        rem % 60,
        since.subsec_micros()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(secs: u64, micros: u32) -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(secs) + Duration::from_micros(u64::from(micros))
    }

    #[test]
    fn timestamps_are_utc_with_microseconds() {
        assert_eq!(utc_timestamp(at(0, 0)), "1970-01-01T00:00:00.000000Z");
        // Leap day and the end of a leap year.
        assert_eq!(
            utc_timestamp(at(951_782_400, 1)),
            "2000-02-29T00:00:00.000001Z"
        );
        assert_eq!(
            utc_timestamp(at(1_293_839_999, 999_999)),
            "2010-12-31T23:59:59.999999Z"
        );
        assert_eq!(
            utc_timestamp(at(1_796_983_200, 0)),
            "2026-12-11T10:00:00.000000Z"
        );
        // Before the epoch: the epoch (no negative times on a running service).
        assert_eq!(
            utc_timestamp(UNIX_EPOCH - Duration::from_secs(1)),
            "1970-01-01T00:00:00.000000Z"
        );
    }

    #[test]
    fn failure_codes_are_fixed() {
        assert_eq!(
            ProbeFailure::of(&sqlx::Error::PoolTimedOut).code(),
            "database_unavailable"
        );
        assert_eq!(ProbeFailure::PermissionDenied.code(), "permission_denied");
    }

    #[test]
    fn a_result_is_stale_after_three_intervals() {
        let probes = Probes::new(Duration::from_millis(10));
        assert!(!probes.is_stale(Instant::now()));
        let old = Instant::now()
            .checked_sub(Duration::from_millis(31))
            .expect("instant");
        assert!(probes.is_stale(old));
    }
}
