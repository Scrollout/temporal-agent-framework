//! Temporal activities of agent-runtime (contract: contracts/internal-contracts.md section 1).
//!
//! Names and payload types are fixed here. `issueRunToken` and `revokeRunToken` are implemented
//! in `token` (T039); `executeInSandbox` and `reportState` in `sandbox` (T054);
//! `deleteSandboxPod` in `sandbox` (T118); cancellation of `executeInSandbox` on `stop` in
//! `sandbox` (T063).
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use temporalio_macros::activities;
use temporalio_sdk::activities::{ActivityContext, ActivityError};

use crate::workflows::run::{RunOutcome, RunState};

mod broker_client;
pub mod metrics;
pub mod sandbox;
pub mod token;

use sandbox::{ExecuteEnd, SandboxError, SandboxService};
use token::{TokenError, TokenService};

/// Activity names from the contract.
pub const ISSUE_RUN_TOKEN: &str = "issueRunToken";
pub const EXECUTE_IN_SANDBOX: &str = "executeInSandbox";
pub const REVOKE_RUN_TOKEN: &str = "revokeRunToken";
pub const REPORT_STATE: &str = "reportState";
pub const DELETE_SANDBOX_POD: &str = "deleteSandboxPod";

/// Longest time the worker holds an activity heartbeat before it sends it (worker option
/// `max_heartbeat_throttle_interval`). The server delivers a cancellation (`stop`) only in the
/// answer to a heartbeat, so this bounds the stop latency while the runner streams. The SDK
/// default is 80% of the heartbeat timeout (24 s for `executeInSandbox`).
pub const HEARTBEAT_THROTTLE_INTERVAL: std::time::Duration = std::time::Duration::from_secs(1);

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

/// Activity set of the run workflow.
pub struct RunActivities {
    tokens: TokenService,
    sandbox: SandboxService,
}

impl RunActivities {
    pub fn new(tokens: TokenService, sandbox: SandboxService) -> Self {
        Self { tokens, sandbox }
    }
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
        self: Arc<Self>,
        ctx: ActivityContext,
        input: ExecuteInSandboxInput,
    ) -> Result<(), ActivityError> {
        // `lastSeq` of the previous attempt. Unreadable details restart at 0: control-api
        // ignores replayed seqs.
        let after_seq = ctx
            .heartbeat_details()
            .deserialize::<u32>()
            .ok()
            .flatten()
            .unwrap_or(0);
        // One task records the heartbeats in order; `execute` takes a plain callback.
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<u32>();
        let beat_ctx = ctx.clone();
        let recorder = tokio::spawn(async move {
            while let Some(seq) = rx.recv().await {
                let _ = beat_ctx.record_heartbeat(seq).await;
            }
        });
        let heartbeat = move |seq: u32| {
            let _ = tx.send(seq);
        };
        // `stop` (T063): the cancellation arrives with the answer to a heartbeat. A worker
        // shutdown past its grace period (T154) and a local timeout cancel too. Every cancel
        // keeps the pod (T153).
        let cancelled = ctx.cancelled();
        let result = self
            .sandbox
            .execute_or_cancel(&input, after_seq, &heartbeat, cancelled)
            .await;
        drop(heartbeat);
        let _ = recorder.await;
        match result {
            Ok(ExecuteEnd::Done) => Ok(()),
            // T124: the run already ended in control-api (a stop stored there first). Not a
            // failure: the workflow ends `stopped` if a stop was requested, and takes the state
            // that control-api holds from the `reportState` answer (T125).
            Ok(ExecuteEnd::RunEnded) => Ok(()),
            // For a worker shutdown, the SDK reports this as a retryable failure (T154).
            Ok(ExecuteEnd::Cancelled) => Err(ActivityError::cancelled()),
            Err(e) => Err(e.into_activity_error()),
        }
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

    #[activity(name = "deleteSandboxPod")]
    pub async fn delete_sandbox_pod(
        self: Arc<Self>,
        _ctx: ActivityContext,
        run_id: String,
    ) -> Result<(), ActivityError> {
        self.sandbox
            .delete_sandbox_pod(&run_id)
            .await
            .map_err(SandboxError::into_activity_error)
    }

    #[activity(name = "reportState")]
    pub async fn report_state(
        self: Arc<Self>,
        _ctx: ActivityContext,
        input: ReportStateInput,
    ) -> Result<Option<RunOutcome>, ActivityError> {
        self.sandbox
            .report_state(&input)
            .await
            .map_err(SandboxError::into_activity_error)
    }
}
