//! Temporal side of `POST /v1/runs` (T055) and `POST /v1/runs/{id}/stop` (T064): starts and
//! signals `agent-runtime.RunWorkflow` (contracts/internal-contracts.md §1).
//!
//! - Task queue `<prefix>.runs`; the prefix is the one agent-runtime polls (configuration).
//! - Workflow ID `run-<runId>`; a second start of the same ID is a success (idempotent).
//! - Input `{ runId, ownerId, prompt }` as JSON.
//! - Signal `stop` with no payload. A workflow that does not exist or is closed is
//!   [`Stopped::NotRunning`], not an error.
//!
//! Errors never hold the prompt.

use std::time::Duration;

use temporalio_client::errors::{WorkflowInteractionError, WorkflowStartError};
use temporalio_client::{
    Client, WorkflowIdReusePolicy, WorkflowSignalOptions, WorkflowStartOptions,
};
use temporalio_common::{HasWorkflowDefinition, SignalDefinition, WorkflowDefinition};

use crate::{RunWorkflowInput, StartFuture, Started, StopFuture, Stopped, WorkflowStarter};

/// Workflow type name, owned by agent-runtime.
pub const WORKFLOW_TYPE: &str = "agent-runtime.RunWorkflow";
/// Suffix of the task queue name: `<prefix>.runs`.
pub const TASK_QUEUE_SUFFIX: &str = "runs";
/// Upper bound for one start call. A start that takes longer fails the run with a readable
/// reason, so `POST /v1/runs` never hangs on an unavailable Temporal.
pub const START_TIMEOUT: Duration = Duration::from_secs(10);
/// Name of the stop signal of the run workflow.
pub const STOP_SIGNAL: &str = "stop";
/// Upper bound for one stop signal call, so `POST /v1/runs/{id}/stop` never hangs.
pub const STOP_TIMEOUT: Duration = Duration::from_secs(10);

/// The task queue of the run workflow: `<prefix>.runs`.
pub fn task_queue_name(prefix: &str) -> String {
    format!("{prefix}.{TASK_QUEUE_SUFFIX}")
}

/// Workflow ID of a run: `run-<runId>`.
pub fn workflow_id(run_id: &str) -> String {
    format!("run-{run_id}")
}

/// Typed handle on `agent-runtime.RunWorkflow` for the client. The result is not read here.
struct RunWorkflowType;

impl WorkflowDefinition for RunWorkflowType {
    type Input = RunWorkflowInput;
    type Output = serde_json::Value;
    fn name(&self) -> &str {
        WORKFLOW_TYPE
    }
}

impl HasWorkflowDefinition for RunWorkflowType {
    type Run = Self;
}

/// The `stop` signal of `RunWorkflow`. No payload: `()` encodes to zero payloads.
struct StopSignal;

impl SignalDefinition for StopSignal {
    type Workflow = RunWorkflowType;
    type Input = ();
    fn name(&self) -> &str {
        STOP_SIGNAL
    }
}

/// Starts `RunWorkflow` through a connected Temporal client.
pub struct TemporalStarter {
    client: Client,
    task_queue: String,
}

impl TemporalStarter {
    /// `task_queue_prefix` is the agent-runtime prefix; the queue is `<prefix>.runs`.
    pub fn new(client: Client, task_queue_prefix: &str) -> Self {
        Self {
            client,
            task_queue: task_queue_name(task_queue_prefix),
        }
    }

    async fn start(&self, input: RunWorkflowInput) -> Result<Started, String> {
        let id = workflow_id(&input.run_id);
        let options = WorkflowStartOptions::new(self.task_queue.as_str(), id.as_str())
            // A run ID is never used twice: a second run of the same ID would duplicate output.
            .id_reuse_policy(WorkflowIdReusePolicy::RejectDuplicate)
            .build();
        let start = self.client.start_workflow(RunWorkflowType, input, options);
        match tokio::time::timeout(START_TIMEOUT, start).await {
            Ok(Ok(_)) => Ok(Started::New),
            Ok(Err(WorkflowStartError::AlreadyStarted { .. })) => Ok(Started::Existing),
            Ok(Err(WorkflowStartError::PayloadConversion(_))) => {
                Err("cannot encode the workflow input".to_owned())
            }
            Ok(Err(WorkflowStartError::Rpc(status))) => Err(format!(
                "Temporal rejected the start: {:?}: {}",
                status.code(),
                status.message()
            )),
            // The error enum is non-exhaustive; its text holds no input.
            Ok(Err(other)) => Err(format!("Temporal start failed: {other}")),
            Err(_) => Err(format!(
                "Temporal did not answer within {} s",
                START_TIMEOUT.as_secs()
            )),
        }
    }

    async fn stop(&self, run_id: String) -> Result<Stopped, String> {
        let handle = self
            .client
            .get_workflow_handle::<RunWorkflowType>(workflow_id(&run_id));
        let signal = handle.signal(StopSignal, (), WorkflowSignalOptions::default());
        match tokio::time::timeout(STOP_TIMEOUT, signal).await {
            Ok(Ok(())) => Ok(Stopped::Signaled),
            // Unknown or closed workflow: nothing to stop.
            Ok(Err(WorkflowInteractionError::NotFound(_))) => Ok(Stopped::NotRunning),
            Ok(Err(WorkflowInteractionError::Rpc(status))) => Err(format!(
                "Temporal rejected the stop signal: {:?}: {}",
                status.code(),
                status.message()
            )),
            // The error enum is non-exhaustive; its text holds no prompt.
            Ok(Err(other)) => Err(format!("Temporal stop signal failed: {other}")),
            Err(_) => Err(format!(
                "Temporal did not answer within {} s",
                STOP_TIMEOUT.as_secs()
            )),
        }
    }
}

impl WorkflowStarter for TemporalStarter {
    fn start_run(&self, input: RunWorkflowInput) -> StartFuture<'_> {
        Box::pin(self.start(input))
    }

    fn stop_run(&self, run_id: String) -> StopFuture<'_> {
        Box::pin(self.stop(run_id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_follow_the_contract() {
        assert_eq!(task_queue_name("agent-runtime"), "agent-runtime.runs");
        assert_eq!(workflow_id("0193a5b2"), "run-0193a5b2");
        assert_eq!(RunWorkflowType.name(), "agent-runtime.RunWorkflow");
        assert_eq!(StopSignal.name(), "stop");
    }

    #[test]
    fn input_is_camel_case_json() {
        let input = RunWorkflowInput {
            run_id: "r".into(),
            owner_id: "o".into(),
            prompt: "p".into(),
        };
        assert_eq!(
            serde_json::to_value(&input).expect("serialize"),
            serde_json::json!({"runId": "r", "ownerId": "o", "prompt": "p"})
        );
    }
}
