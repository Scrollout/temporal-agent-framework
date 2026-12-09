//! Temporal activities of agent-runtime (contract: contracts/internal-contracts.md section 1).
//!
//! Names and payload types are fixed here. `issueRunToken` and `revokeRunToken` are implemented
//! in `token` (T039); `executeInSandbox` and `reportState` stay stubs until their tasks.
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use temporalio_macros::activities;
use temporalio_sdk::{
    ApplicationFailure,
    activities::{ActivityContext, ActivityError},
};

use crate::workflows::run::RunState;

mod broker_client;
pub mod metrics;
pub mod sandbox;
pub mod token;

use token::{TokenError, TokenService};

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

/// Activity set of the run workflow. `executeInSandbox` and `reportState` are still stubs: they
/// return a non-retryable "unimplemented".
pub struct RunActivities {
    tokens: TokenService,
}

impl RunActivities {
    pub fn new(tokens: TokenService) -> Self {
        Self { tokens }
    }
}

fn unimplemented_activity(name: &str) -> ActivityError {
    ActivityError::application(ApplicationFailure::non_retryable(format!(
        "unimplemented activity {name}"
    )))
}

#[activities]
impl RunActivities {
    #[activity(name = "issueRunToken")]
    pub async fn issue_run_token(
        self: Arc<Self>,
        _ctx: ActivityContext,
        run_id: String,
    ) -> Result<IssuedToken, ActivityError> {
        self.tokens
            .issue(&run_id)
            .await
            .map_err(TokenError::into_activity_error)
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
        self: Arc<Self>,
        _ctx: ActivityContext,
        run_id: String,
    ) -> Result<(), ActivityError> {
        self.tokens
            .revoke(&run_id)
            .await
            .map_err(TokenError::into_activity_error)
    }

    #[activity(name = "reportState")]
    pub async fn report_state(
        _ctx: ActivityContext,
        _input: ReportStateInput,
    ) -> Result<(), ActivityError> {
        Err(unimplemented_activity(REPORT_STATE))
    }
}
