//! Options of the agent-runtime worker (T043, T154). `cmd/worker/main.rs` and the worker tests
//! use them.
//!
//! Shutdown (T154): after a shutdown starts (SIGTERM), the worker stops polling and waits for
//! running activities at most `shutdown_grace`. Then the SDK cancels each one with the reason
//! "worker shutdown". `executeInSandbox` ends as on every cancel: it stops forwarding and keeps
//! the pod (T153). The SDK reports a cancel for a worker shutdown as a retryable failure (type
//! `WorkerShutdown`) with the last heartbeat details. The server starts the retry at once, and
//! the retry reattaches from `lastSeq`. Without the grace period the worker waits for each run.
use std::time::Duration;

use temporalio_sdk::WorkerOptions;

use crate::activities::{HEARTBEAT_THROTTLE_INTERVAL, RunActivities};
use crate::workflows::run::RunWorkflow;

/// Worker options: `RunWorkflow`, its activities, the heartbeat throttle, and the shutdown grace
/// period.
pub fn options(
    task_queue: &str,
    activities: RunActivities,
    shutdown_grace: Duration,
) -> Result<WorkerOptions, String> {
    Ok(WorkerOptions::new(task_queue)
        .register_workflow::<RunWorkflow>()
        .map_err(|e| format!("cannot register the workflow: {e}"))?
        .register_activities(activities)
        .max_heartbeat_throttle_interval(HEARTBEAT_THROTTLE_INTERVAL)
        .graceful_shutdown_period(shutdown_grace)
        .build())
}
