//! Run reconciler (T121; SC-001, FR-007b).
//!
//! `POST /v1/runs` stores the run, then starts `RunWorkflow`. If control-api stops between the
//! two steps, the run has no workflow: it would stay `running` for good and hold a slot of the
//! run limit. The reconciler closes that gap.
//!
//! - At startup, and then at a configured interval, it lists the `running` runs of the owner
//!   that are older than a configured minimum age.
//! - For each one it starts `RunWorkflow` again. The workflow ID is `run-<runId>`, so a run that
//!   already has a workflow is not started twice (`Started::Existing`).
//! - If the workflow exists, the reconciler describes it (T183). If it is closed, the run never
//!   got its final state (e.g. `reportState` ended non-retryable): the reconciler stores the
//!   workflow result state, or `failed` with a readable reason. So the run frees its slot of the
//!   run limit. A running workflow is left alone.
//! - A start whose outcome is unknown (T203: e.g. a timeout in `POST /v1/runs`) leaves the run
//!   `running`; the next pass resolves it as above. A definitely rejected start ends the run
//!   `failed` with a readable reason, as `POST /v1/runs` does.
//! - The minimum age is longer than the start timeout of `POST /v1/runs`, so a start in
//!   progress is never raced.
//!
//! A failed pass is logged and tried again at the next interval. Logs never hold the prompt.

use std::time::Duration;

use tokio::sync::watch;
use tracing::Instrument;

use crate::http::runs::START_FAILED_REASON;
use crate::store::{FinalOutcome, FinalState, RunStore, StoreError};
use crate::{RunWorkflowInput, StartError, Started, WorkflowStarter, WorkflowStatus};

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
    /// Runs whose workflow exists and runs (or ended the run itself meanwhile).
    pub already_started: u32,
    /// Runs whose workflow is closed: the run now has the final state (T183).
    pub ended: u32,
    /// Runs whose start, describe or final state failed; the next pass tries again.
    pub failed: u32,
}

/// One pass: starts the workflow of each running run older than `min_age` that has none, and
/// ends each one whose workflow is closed.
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
            Ok(Started::Existing) => {
                match end_if_closed(store, starter, owner_id, &id)
                    .instrument(telemetry::run_span(&id))
                    .await
                {
                    Ok(true) => report.ended += 1,
                    Ok(false) => report.already_started += 1,
                    Err(e) => {
                        tracing::error!(run_id = %id, error = %e, "reconciler could not check the workflow");
                        report.failed += 1;
                    }
                }
            }
            Err(StartError::Rejected(e)) => {
                tracing::error!(run_id = %id, error = %e, "reconciler start was rejected: the run ends failed");
                let failed = FinalState::Failed {
                    reason: Some(START_FAILED_REASON.to_owned()),
                };
                match store.set_final_state(owner_id, &id, &failed).await {
                    Ok(FinalOutcome::Changed(_)) => report.ended += 1,
                    // Ended meanwhile (e.g. stopped): nothing to do.
                    Ok(_) => report.already_started += 1,
                    Err(e) => {
                        tracing::error!(run_id = %id, error = %e, "reconciler could not end the rejected run");
                        report.failed += 1;
                    }
                }
            }
            Err(StartError::Unknown(e)) => {
                tracing::error!(run_id = %id, error = %e, "reconciler could not start the workflow");
                report.failed += 1;
            }
        }
    }
    Ok(report)
}

/// If the workflow of the run is closed: stores its final state. True if the run changed.
async fn end_if_closed(
    store: &RunStore,
    starter: &dyn WorkflowStarter,
    owner_id: &str,
    id: &str,
) -> Result<bool, String> {
    let final_state = match starter.describe_run(id.to_owned()).await? {
        WorkflowStatus::Closed(final_state) => final_state,
        WorkflowStatus::Running | WorkflowStatus::NotFound => return Ok(false),
    };
    let outcome = store
        .set_final_state(owner_id, id, &final_state)
        .await
        .map_err(|e| e.to_string())?;
    if matches!(outcome, FinalOutcome::Changed(_)) {
        tracing::warn!(
            run_id = %id,
            state = %final_state.state(),
            "run workflow was closed: final state stored by the reconciler"
        );
        return Ok(true);
    }
    Ok(false)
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
                    ended = report.ended,
                    failed = report.failed,
                    "reconcile pass done"
                );
            }
            Err(e) => tracing::error!(error = %e, "reconcile pass failed: reading runs"),
        }
    }
}
