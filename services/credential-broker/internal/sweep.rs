//! Audit sweeper: ends `pending` audit records older than the configured age (spec 002, T095;
//! property P-AUDIT-03: no audit record stays `pending` longer than the configured age).
//!
//! Source: specs/001-tracer-bullet/data-model.md ("CredentialUseRecord");
//! services/credential-broker/verification/run_tokens.qnt (`tick`, `sweep`, `P_AUDIT_03`).
//!
//! A `pending` record is a credential use with an unknown result: the broker stopped, or the
//! completion failed, after the upstream call (`proxy`, "Error paths"). The sweeper gives it the
//! final outcome `unknown_result`. The use stays on record.
//!
//! - A timer ([`Sweeper::run`]) sweeps at startup and then every
//!   `BROKER_AUDIT_SWEEP_INTERVAL_SECONDS`. Each sweep calls `end_stale_credential_uses` (migration
//!   0006) in one transaction with a statement timeout, and ends within [`SWEEP_DEADLINE`].
//! - Sweep age ([`SweepConfig::min_age`]) = `INVARIANT_MAX_PENDING_AGE_SECONDS` − interval −
//!   [`SWEEP_DEADLINE`]. Two sweeps start at most interval + deadline apart, so a record is
//!   `pending` for at most the configured age if each sweep succeeds (the model's timing
//!   assumption). The age must be at least [`crate::proxy::LONGEST_PENDING_USE`], so a live
//!   request keeps its record.
//! - Metric: counter `credential_broker.audit.sweep.ended`, no attributes. Logs: the count and a
//!   fixed failure code only; never a run id or a record value.
//! - The probe (`crate::invariants`) still counts old `pending` records: it detects a sweeper that
//!   does not run.

use std::time::Duration;

use tokio::sync::watch;

/// Final outcome of a swept record (migration 0006).
pub const ENDED_OUTCOME: &str = "unknown_result";
/// Counter of the records that the sweeper ended.
pub const METRIC_SWEEP_ENDED: &str = "credential_broker.audit.sweep.ended";
/// Upper bound of one sweep: the wait for a pool connection, the transaction, and the update.
/// Also its statement timeout.
pub const SWEEP_DEADLINE: Duration = Duration::from_secs(5);

/// Settings of the sweeper (constitution VIII: from configuration).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SweepConfig {
    /// Time between two sweeps (`BROKER_AUDIT_SWEEP_INTERVAL_SECONDS`).
    pub interval: Duration,
    /// A `pending` record older than this is ended.
    pub min_age: Duration,
}

impl SweepConfig {
    /// The sweep age for `max_pending_age` (`INVARIANT_MAX_PENDING_AGE_SECONDS`) and `interval`:
    /// `max_pending_age − interval − SWEEP_DEADLINE`. `None` if it is below
    /// [`crate::proxy::LONGEST_PENDING_USE`]: the sweeper would end the records of live requests.
    pub fn new(max_pending_age: Duration, interval: Duration) -> Option<Self> {
        let min_age = max_pending_age
            .checked_sub(interval)?
            .checked_sub(SWEEP_DEADLINE)?;
        (min_age >= crate::proxy::LONGEST_PENDING_USE).then_some(Self { interval, min_age })
    }
}

/// Why a sweep ended no records. Fixed codes only.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SweepFailure {
    /// The database did not answer, refused the connection, or the sweep timed out.
    DatabaseUnavailable,
    /// The runtime role cannot run the function (e.g. a failed migration).
    PermissionDenied,
}

impl SweepFailure {
    pub fn code(self) -> &'static str {
        match self {
            Self::DatabaseUnavailable => "database_unavailable",
            Self::PermissionDenied => "permission_denied",
        }
    }

    /// `42501` (insufficient privilege) and `42883` (no such function): the role cannot run the
    /// function; every other error: the database is not available.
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

/// Ends each `pending` record older than `min_age` in one transaction with the statement timeout
/// [`SWEEP_DEADLINE`]. Returns the number of records it ended. The conformance test
/// (tests/conformance/run_tokens.rs, step `sweep`) calls it too.
pub async fn end_stale(pool: &sqlx::PgPool, min_age: Duration) -> Result<i64, sqlx::Error> {
    let min_age = i32::try_from(min_age.as_secs()).unwrap_or(i32::MAX);
    let timeout_ms = SWEEP_DEADLINE.as_millis().to_string();
    let mut tx = pool.begin().await?;
    sqlx::query_file!("queries/invariants/statement_timeout.sql", timeout_ms)
        .fetch_one(&mut *tx)
        .await?;
    let row = sqlx::query_file!("queries/audit/end_stale.sql", min_age)
        .fetch_one(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(row.ended)
}

/// Runs the sweep on a timer. Cheap to clone.
#[derive(Clone)]
pub struct Sweeper {
    pool: sqlx::PgPool,
    config: SweepConfig,
    ended: telemetry::Counter,
}

impl Sweeper {
    /// `pool` connects as `credential_broker_runtime`.
    pub fn new(pool: sqlx::PgPool, config: SweepConfig, meter: &telemetry::RedactingMeter) -> Self {
        Self {
            pool,
            config,
            ended: meter.counter(METRIC_SWEEP_ENDED),
        }
    }

    /// One sweep within [`SWEEP_DEADLINE`]. Returns the number of records it ended.
    pub async fn run_once(&self) -> Result<u64, SweepFailure> {
        let sweep = end_stale(&self.pool, self.config.min_age);
        let result = match tokio::time::timeout(SWEEP_DEADLINE, sweep).await {
            Ok(Ok(n)) => Ok(u64::try_from(n).unwrap_or(0)),
            Ok(Err(e)) => Err(SweepFailure::of(&e)),
            Err(_) => Err(SweepFailure::DatabaseUnavailable),
        };
        match result {
            Ok(0) => {}
            Ok(n) => {
                self.ended.add(n, &[]);
                tracing::warn!(
                    count = n,
                    "ended pending audit records with an unknown result"
                );
            }
            Err(failure) => tracing::warn!(reason = failure.code(), "audit sweep failed"),
        }
        result
    }

    /// Sweeps at startup, then every interval, until `shutdown` turns `true`.
    pub async fn run(self, mut shutdown: watch::Receiver<bool>) {
        let mut ticks = tokio::time::interval(self.config.interval);
        ticks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tokio::select! {
                _ = ticks.tick() => {}
                _ = shutdown.wait_for(|stop| *stop) => return,
            }
            let _ = self.run_once().await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sweep_age_leaves_room_for_the_interval_and_the_deadline() {
        let secs = Duration::from_secs;
        let c = SweepConfig::new(secs(900), secs(60)).expect("defaults");
        assert_eq!(c.min_age, secs(835));
        assert_eq!(c.interval, secs(60));
        assert_eq!(
            SweepConfig::new(secs(375), secs(60)).map(|c| c.min_age),
            Some(secs(310))
        );
        assert_eq!(SweepConfig::new(secs(374), secs(60)), None);
        assert_eq!(SweepConfig::new(secs(60), secs(120)), None);
    }

    #[test]
    fn failure_codes_are_fixed() {
        assert_eq!(
            SweepFailure::of(&sqlx::Error::PoolTimedOut).code(),
            "database_unavailable"
        );
        assert_eq!(SweepFailure::PermissionDenied.code(), "permission_denied");
    }
}
