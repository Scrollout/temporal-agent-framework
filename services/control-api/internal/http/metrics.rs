//! Metrics of control-api (FR-016, constitution VII).
//!
//! | Name                          | Type    | Attributes |
//! |-------------------------------|---------|------------|
//! | `control_api.runs.started`    | counter | none       |
//! | `control_api.runs.rejected`   | counter | `reason`   |
//! | `control_api.runs.recovered`  | counter | none       |
//!
//! `recovered` counts runs whose missing workflow the reconciler started
//! (`crate::reconcile`, T121). `reason` is `limit` (a start above the running maximum). No run
//! id, no prompt in attributes: the correlation to a run is in the traces and logs.

use telemetry::{Counter, RedactingMeter};

pub const METER_NAME: &str = "control-api";
pub const METRIC_RUNS_STARTED: &str = "control_api.runs.started";
pub const METRIC_RUNS_REJECTED: &str = "control_api.runs.rejected";

/// Instruments of the HTTP layer. Cheap to clone.
#[derive(Clone)]
pub struct Metrics {
    started: Counter,
    rejected: Counter,
}

impl Metrics {
    pub fn new(meter: &RedactingMeter) -> Self {
        Self {
            started: meter.counter(METRIC_RUNS_STARTED),
            rejected: meter.counter(METRIC_RUNS_REJECTED),
        }
    }

    /// A run was stored in state `running`.
    pub fn run_started(&self) {
        self.started.add(1, &[]);
    }

    /// A start was refused because the running maximum is reached.
    pub fn start_rejected_by_limit(&self) {
        self.rejected
            .add(1, &[opentelemetry::KeyValue::new("reason", "limit")]);
    }
}
