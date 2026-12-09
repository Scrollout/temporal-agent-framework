//! Temporal side of `POST /v1/runs` (T055): starts `agent-runtime.RunWorkflow`
//! (contracts/internal-contracts.md §1).
//!
//! - Task queue `<prefix>.runs`; the prefix is the one agent-runtime polls (configuration).
//! - Workflow ID `run-<runId>`; a second start of the same ID is a success (idempotent).
//! - Input `{ runId, ownerId, prompt }` as JSON.
//!
//! Errors never hold the prompt.

use std::time::Duration;

use temporalio_client::errors::WorkflowStartError;
use temporalio_client::{Client, WorkflowIdReusePolicy, WorkflowStartOptions};
use temporalio_common::{HasWorkflowDefinition, WorkflowDefinition};

use crate::{RunWorkflowInput, StartFuture, Started, WorkflowStarter};

/// Workflow type name, owned by agent-runtime.
pub const WORKFLOW_TYPE: &str = "agent-runtime.RunWorkflow";
/// Suffix of the task queue name: `<prefix>.runs`.
pub const TASK_QUEUE_SUFFIX: &str = "runs";
/// Upper bound for one start call. A start that takes longer fails the run with a readable
/// reason, so `POST /v1/runs` never hangs on an unavailable Temporal.
pub const START_TIMEOUT: Duration = Duration::from_secs(10);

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
}

impl WorkflowStarter for TemporalStarter {
    fn start_run(&self, input: RunWorkflowInput) -> StartFuture<'_> {
        Box::pin(self.start(input))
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
