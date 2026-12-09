//! Temporal activities of agent-runtime (contract: contracts/internal-contracts.md section 1).
//!
//! T036 stub: names and payload types are fixed here; the bodies belong to T039 (token
//! activities) and to the later tasks for `executeInSandbox` and `reportState`.
use serde::{Deserialize, Serialize};
use temporalio_macros::activities;
use temporalio_sdk::{
    ApplicationFailure,
    activities::{ActivityContext, ActivityError},
};

use crate::workflows::run::RunState;

/// Activity names from the contract.
pub const ISSUE_RUN_TOKEN: &str = "issueRunToken";
pub const EXECUTE_IN_SANDBOX: &str = "executeInSandbox";
pub const REVOKE_RUN_TOKEN: &str = "revokeRunToken";
pub const REPORT_STATE: &str = "reportState";

/// Output of `issueRunToken`: the per-run Secret name. The token itself never leaves the activity.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct IssuedToken {
    pub secret_name: String,
}

/// Input of `executeInSandbox`. `owner_id` is the `X-Owner-Id` for chunk forwarding.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ExecuteInSandboxInput {
    pub run_id: String,
    pub owner_id: String,
    pub prompt: String,
    pub secret_name: String,
}

/// Input of `reportState`. `owner_id` is the `X-Owner-Id` of the ingest call.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ReportStateInput {
    pub run_id: String,
    pub owner_id: String,
    pub state: RunState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failure_reason: Option<String>,
}

/// Activity set of the run workflow. Stub: every body returns a non-retryable "unimplemented".
pub struct RunActivities;

fn unimplemented_activity(name: &str) -> ActivityError {
    ActivityError::application(ApplicationFailure::non_retryable(format!(
        "unimplemented activity {name}"
    )))
}

#[activities]
impl RunActivities {
    #[activity(name = "issueRunToken")]
    pub async fn issue_run_token(
        _ctx: ActivityContext,
        _run_id: String,
    ) -> Result<IssuedToken, ActivityError> {
        Err(unimplemented_activity(ISSUE_RUN_TOKEN))
    }

    #[activity(name = "executeInSandbox")]
    pub async fn execute_in_sandbox(
        _ctx: ActivityContext,
        _input: ExecuteInSandboxInput,
    ) -> Result<(), ActivityError> {
        Err(unimplemented_activity(EXECUTE_IN_SANDBOX))
    }

    #[activity(name = "revokeRunToken")]
    pub async fn revoke_run_token(
        _ctx: ActivityContext,
        _run_id: String,
    ) -> Result<(), ActivityError> {
        Err(unimplemented_activity(REVOKE_RUN_TOKEN))
    }

    #[activity(name = "reportState")]
    pub async fn report_state(
        _ctx: ActivityContext,
        _input: ReportStateInput,
    ) -> Result<(), ActivityError> {
        Err(unimplemented_activity(REPORT_STATE))
    }
}
