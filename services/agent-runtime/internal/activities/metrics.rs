//! Activity metrics (T099, FR-016, constitution VII).
//!
//! | Name                               | Type      | Attributes                          |
//! |------------------------------------|-----------|-------------------------------------|
//! | `agent_runtime.activity.executions`| counter   | `activity`, `outcome`               |
//! | `agent_runtime.activity.duration`  | histogram | `activity`, `outcome` (seconds)     |
//!
//! `activity` is a contract activity name (`issueRunToken`, `revokeRunToken`). `outcome` is `ok`,
//! `retryable_error` or `fatal_error`. Both sets are fixed: no run id, no token, no error text in
//! attributes. The correlation to a run is in the traces and logs.
//!
//! Metrics are emitted from activity code only, never from workflow code (determinism).

use std::future::Future;
use std::time::Instant;

use opentelemetry::KeyValue;
use telemetry::{Counter, Histogram, RedactingMeter};

use super::token::TokenError;

pub const METER_NAME: &str = "agent-runtime";
pub const METRIC_EXECUTIONS: &str = "agent_runtime.activity.executions";
pub const METRIC_DURATION: &str = "agent_runtime.activity.duration";

/// Instruments of the activities. Cheap to clone.
#[derive(Clone)]
pub struct ActivityMetrics {
    executions: Counter,
    duration: Histogram,
}

impl ActivityMetrics {
    pub fn new(meter: &RedactingMeter) -> Self {
        Self {
            executions: meter.counter(METRIC_EXECUTIONS),
            duration: meter.histogram(METRIC_DURATION),
        }
    }

    /// Metrics on the process meter (no-op until `telemetry::init`).
    pub fn global() -> Self {
        Self::new(&telemetry::meter(METER_NAME))
    }

    /// Runs `work`, then counts it and records its duration in seconds.
    pub async fn observe<T>(
        &self,
        activity: &'static str,
        work: impl Future<Output = Result<T, TokenError>>,
    ) -> Result<T, TokenError> {
        let started = Instant::now();
        let result = work.await;
        let outcome = match &result {
            Ok(_) => "ok",
            Err(e) if e.retryable => "retryable_error",
            Err(_) => "fatal_error",
        };
        let attrs = [
            KeyValue::new("activity", activity),
            KeyValue::new("outcome", outcome),
        ];
        self.executions.add(1, &attrs);
        self.duration
            .record(started.elapsed().as_secs_f64(), &attrs);
        result
    }
}
