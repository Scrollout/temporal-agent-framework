//! `agent-runtime.RunWorkflow` (contract: contracts/internal-contracts.md section 1).
//!
//! T036 stub: types and names are fixed here; the body belongs to T038.
use std::time::Duration;

use serde::{Deserialize, Serialize};
use temporalio_macros::{workflow, workflow_methods};
use temporalio_sdk::{ApplicationFailure, WorkflowContext, WorkflowContextView, WorkflowResult};

/// Workflow type name.
pub const WORKFLOW_TYPE: &str = "agent-runtime.RunWorkflow";

/// Retry policy of `executeInSandbox`: T038 MUST set `maximum_attempts` to this value and
/// `initial_interval` to this value (coefficient 2.0), so a retryable failure ends in
/// `failed` within a few seconds. The tests rely on both constants.
pub const EXECUTE_MAX_ATTEMPTS: i32 = 3;
pub const EXECUTE_RETRY_INITIAL_INTERVAL: Duration = Duration::from_millis(200);

/// Run states (data-model.md, Run.state).
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum RunState {
    #[default]
    Running,
    Completed,
    Stopped,
    Failed,
}

/// Workflow input `{ runId, ownerId, prompt }`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RunInput {
    pub run_id: String,
    pub owner_id: String,
    pub prompt: String,
}

/// Workflow result and `state` query result: `{ state, failureReason? }`.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RunOutcome {
    pub state: RunState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failure_reason: Option<String>,
}

#[workflow]
#[derive(Default)]
pub struct RunWorkflow {
    outcome: RunOutcome,
}

#[workflow_methods]
impl RunWorkflow {
    #[run(name = "agent-runtime.RunWorkflow")]
    pub async fn run(
        _ctx: &mut WorkflowContext<Self>,
        _input: RunInput,
    ) -> WorkflowResult<RunOutcome> {
        Err(ApplicationFailure::non_retryable("unimplemented: RunWorkflow (T038)").into())
    }

    #[query]
    pub fn state(&self, _ctx: &WorkflowContextView) -> RunOutcome {
        self.outcome.clone()
    }
}
