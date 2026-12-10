//! Activity metrics (T099, T157, FR-016, constitution VII).
//!
//! | Name                                    | Type      | Attributes                      |
//! |-----------------------------------------|-----------|---------------------------------|
//! | `agent_runtime.activity.executions`     | counter   | `activity`, `outcome`           |
//! | `agent_runtime.activity.duration`       | histogram | `activity`, `outcome` (seconds) |
//! | `agent_runtime.sandbox.events`          | counter   | `event`                         |
//! | `agent_runtime.sandbox.chunks_forwarded`| counter   | none                            |
//!
//! `activity` is a contract activity name (`issueRunToken`, `revokeRunToken`,
//! `executeInSandbox`, `deleteSandboxPod`, `reportState`). `outcome` is `ok`, `retryable_error`,
//! `fatal_error`, or `cancelled` (`executeInSandbox` only: a stop, a worker shutdown, a local
//! timeout). `event` is one of [`SandboxEvent`]. `chunks_forwarded` counts the chunks that
//! control-api accepted. All sets are fixed: no run id, no token, no error text in attributes.
//! The correlation to a run is in the traces and logs (spans carry `run_id`).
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
pub const METRIC_SANDBOX_EVENTS: &str = "agent_runtime.sandbox.events";
pub const METRIC_CHUNKS_FORWARDED: &str = "agent_runtime.sandbox.chunks_forwarded";

/// Outcome of one activity execution (attribute `outcome`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Ok,
    RetryableError,
    FatalError,
    Cancelled,
}

impl Outcome {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::RetryableError => "retryable_error",
            Self::FatalError => "fatal_error",
            Self::Cancelled => "cancelled",
        }
    }

    /// `ok`, or the error class from `retryable`.
    pub fn of<T, E>(result: &Result<T, E>, retryable: impl Fn(&E) -> bool) -> Self {
        match result {
            Ok(_) => Self::Ok,
            Err(e) if retryable(e) => Self::RetryableError,
            Err(_) => Self::FatalError,
        }
    }
}

/// Events of `executeInSandbox` (attribute `event`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SandboxEvent {
    /// The first attempt created the pod.
    PodCreated,
    /// An attempt reattached to the pod of an earlier attempt.
    PodReattached,
    /// The runner printed `done`.
    RunnerDone,
    /// The runner printed `error`.
    RunnerError,
    /// control-api answered `409` to chunks: the run has ended there (T124).
    RunEnded,
    /// The activity was cancelled and stopped forwarding.
    Cancelled,
}

impl SandboxEvent {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::PodCreated => "pod_created",
            Self::PodReattached => "pod_reattached",
            Self::RunnerDone => "runner_done",
            Self::RunnerError => "runner_error",
            Self::RunEnded => "run_ended",
            Self::Cancelled => "cancelled",
        }
    }
}

/// Instruments of the activities. Cheap to clone.
#[derive(Clone)]
pub struct ActivityMetrics {
    executions: Counter,
    duration: Histogram,
    sandbox_events: Counter,
    chunks_forwarded: Counter,
}

impl ActivityMetrics {
    pub fn new(meter: &RedactingMeter) -> Self {
        Self {
            executions: meter.counter(METRIC_EXECUTIONS),
            duration: meter.histogram(METRIC_DURATION),
            sandbox_events: meter.counter(METRIC_SANDBOX_EVENTS),
            chunks_forwarded: meter.counter(METRIC_CHUNKS_FORWARDED),
        }
    }

    /// Counts one execution of `activity` and records its duration since `started`.
    pub fn record(&self, activity: &'static str, outcome: Outcome, started: Instant) {
        let attrs = [
            KeyValue::new("activity", activity),
            KeyValue::new("outcome", outcome.as_str()),
        ];
        self.executions.add(1, &attrs);
        self.duration
            .record(started.elapsed().as_secs_f64(), &attrs);
    }

    /// Counts one sandbox event.
    pub fn event(&self, event: SandboxEvent) {
        self.sandbox_events
            .add(1, &[KeyValue::new("event", event.as_str())]);
    }

    /// Counts chunks that control-api accepted.
    pub fn chunks_forwarded(&self, count: usize) {
        self.chunks_forwarded.add(count as u64, &[]);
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
        self.record(activity, Outcome::of(&result, |e| e.retryable), started);
        result
    }
}
