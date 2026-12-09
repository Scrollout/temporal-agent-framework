//! Run reconciler (T121; SC-001, FR-007b).
//!
//! `POST /v1/runs` stores the run, then starts `RunWorkflow`. If control-api stops between the
//! two steps, the run has no workflow: it would stay `running` for good and hold a slot of the
//! run limit. The reconciler closes that gap.
//!
//! - At startup, and then at a configured interval, it lists the `running` runs of the owner
//!   that are older than a configured minimum age.
//! - For each one it starts `RunWorkflow` again. The workflow ID is `run-<runId>`, so a run that
//!   already has a workflow (running or closed) is left alone (`Started::Existing`).
//! - The minimum age is longer than the start timeout of `POST /v1/runs`, so a start in
//!   progress is never raced.
//!
//! A failed pass is logged and tried again at the next interval. Logs never hold the prompt.

use std::time::Duration;

use tokio::sync::watch;
use tracing::Instrument;

use crate::store::{RunStore, StoreError};
use crate::{RunWorkflowInput, Started, WorkflowStarter};

/// Counter of runs whose missing workflow the reconciler started.
pub const METRIC_RUNS_RECOVERED: &str = "control_api.runs.recovered";

/// Settings of the reconciler (constitution VIII: from configuration).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReconcileConfig {
    /// Time between two passes.
    pub interval: Duration,
    /// Only runs older than this are checked. Longer than the workflow start timeout.
    pub min_age: Duration,
}

/// Result of one pass.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct ReconcileReport {
    /// Runs that had no workflow; it is started now.
    pub recovered: u32,
    /// Runs that already have a workflow.
    pub already_started: u32,
    /// Runs whose start failed; the next pass tries again.
    pub failed: u32,
}

/// One pass: starts the workflow of each running run older than `min_age` that has none.
pub async fn reconcile_once(
    store: &RunStore,
    starter: &dyn WorkflowStarter,
    owner_id: &str,
    min_age: Duration,
) -> Result<ReconcileReport, StoreError> {
    let mut report = ReconcileReport::default();
    for run in store.stale_running(owner_id, min_age).await? {
        let id = run.id.clone();
        let input = RunWorkflowInput {
            run_id: run.id,
            owner_id: owner_id.to_owned(),
            prompt: run.prompt,
        };
        let result = starter
            .start_run(input)
            .instrument(telemetry::run_span(&id))
            .await;
        match result {
            Ok(Started::New) => {
                tracing::warn!(run_id = %id, "run had no workflow: workflow started by the reconciler");
                report.recovered += 1;
            }
            Ok(Started::Existing) => report.already_started += 1,
            Err(e) => {
                tracing::error!(run_id = %id, error = %e, "reconciler could not start the workflow");
                report.failed += 1;
            }
        }
    }
    Ok(report)
}

/// Runs a pass at once and then every `config.interval`, until `shutdown` turns `true`.
pub async fn run(
    store: RunStore,
    starter: std::sync::Arc<dyn WorkflowStarter>,
    owner_id: String,
    config: ReconcileConfig,
    mut shutdown: watch::Receiver<bool>,
) {
    let recovered =
        telemetry::meter(crate::http::metrics::METER_NAME).counter(METRIC_RUNS_RECOVERED);
    let mut ticker = tokio::time::interval(config.interval);
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        tokio::select! {
            _ = ticker.tick() => {}
            _ = shutdown.wait_for(|stop| *stop) => return,
        }
        match reconcile_once(&store, starter.as_ref(), &owner_id, config.min_age).await {
            Ok(report) => {
                if report.recovered > 0 {
                    recovered.add(u64::from(report.recovered), &[]);
                }
                tracing::debug!(
                    recovered = report.recovered,
                    already_started = report.already_started,
                    failed = report.failed,
                    "reconcile pass done"
                );
            }
            Err(e) => tracing::error!(error = %e, "reconcile pass failed: reading runs"),
        }
    }
}
