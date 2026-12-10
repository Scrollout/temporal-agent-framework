//! Temporal activities of agent-runtime (contract: contracts/internal-contracts.md section 1).
//!
//! Names and payload types are fixed here. `issueRunToken` and `revokeRunToken` are implemented
//! in `token` (T039); `executeInSandbox` and `reportState` in `sandbox` (T054);
//! `deleteSandboxPod` in `sandbox` (T118); cancellation of `executeInSandbox` on `stop` in
//! `sandbox` (T063).
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use temporalio_macros::activities;
use temporalio_sdk::activities::{ActivityContext, ActivityError, ActivityHeartbeatDetails};

use crate::workflows::run::{EXECUTE_MAX_ATTEMPTS, RunOutcome, RunState};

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

/// Heartbeat details of `executeInSandbox` (T158): `{ lastSeq, sandboxErrors }`.
///
/// `lastSeq` is the last forwarded `seq`; a retry continues after it. `sandboxErrors` counts the
/// earlier attempts that ended with a retryable sandbox error. The server keeps the details from
/// one attempt to the next, also across a worker shutdown (the failure carries them) and a
/// heartbeat timeout (the server holds the last heartbeat). So an attempt that ended by worker
/// loss leaves the count unchanged: worker loss does not use the sandbox error budget.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ExecuteProgress {
    pub last_seq: u32,
    #[serde(default)]
    pub sandbox_errors: u32,
}

/// Heartbeat details as written before T158 (a bare `lastSeq`) or since.
#[derive(Deserialize)]
#[serde(untagged)]
enum HeartbeatDetails {
    Progress(ExecuteProgress),
    LastSeq(u32),
}

impl ExecuteProgress {
    /// Progress from the heartbeat details of the previous attempt. No details or unreadable
    /// details give the start (`lastSeq` 0): control-api ignores replayed seqs.
    pub fn from_details(details: &ActivityHeartbeatDetails) -> Self {
        match details.deserialize::<HeartbeatDetails>() {
            Ok(Some(HeartbeatDetails::Progress(p))) => p,
            Ok(Some(HeartbeatDetails::LastSeq(last_seq))) => Self {
                last_seq,
                sandbox_errors: 0,
            },
            _ => Self::default(),
        }
    }

    /// After a retryable sandbox error: the progress for the next attempt, or `None` if this
    /// error uses up the budget of [`EXECUTE_MAX_ATTEMPTS`] sandbox errors. Then the error is
    /// final (non-retryable).
    pub fn after_sandbox_error(self) -> Option<Self> {
        let sandbox_errors = self.sandbox_errors + 1;
        (sandbox_errors < EXECUTE_MAX_ATTEMPTS as u32).then_some(Self {
            sandbox_errors,
            ..self
        })
    }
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
        // Progress of the previous attempt: `lastSeq` and the sandbox errors so far (T158).
        let progress = ExecuteProgress::from_details(ctx.heartbeat_details());
        // One task records the heartbeats in order; `execute` takes a plain callback.
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<ExecuteProgress>();
        let beat_ctx = ctx.clone();
        let recorder = tokio::spawn(async move {
            while let Some(details) = rx.recv().await {
                let _ = beat_ctx.record_heartbeat(details).await;
            }
        });
        let last_seq = std::sync::atomic::AtomicU32::new(progress.last_seq);
        let heartbeat = |seq: u32| {
            last_seq.store(seq, std::sync::atomic::Ordering::Relaxed);
            let _ = tx.send(ExecuteProgress {
                last_seq: seq,
                ..progress
            });
        };
        // `stop` (T063): the cancellation arrives with the answer to a heartbeat. A worker
        // shutdown past its grace period (T154) and a local timeout cancel too. Every cancel
        // keeps the pod (T153).
        let cancelled = ctx.cancelled();
        let result = self
            .sandbox
            .execute_or_cancel(&input, progress.last_seq, &heartbeat, cancelled)
            .await;
        let progress = ExecuteProgress {
            last_seq: last_seq.load(std::sync::atomic::Ordering::Relaxed),
            ..progress
        };
        // A retryable sandbox error uses the budget (T158). The last heartbeat before the
        // failure carries the new count: the failure takes it to the next attempt.
        let result = match result {
            Err(e) if e.retryable => match progress.after_sandbox_error() {
                Some(next) => {
                    let _ = tx.send(next);
                    Err(e)
                }
                None => Err(e.into_final()),
            },
            other => other,
        };
        drop(tx);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sandbox_errors_use_the_budget_and_the_last_one_is_final() {
        let mut progress = ExecuteProgress {
            last_seq: 7,
            sandbox_errors: 0,
        };
        for _ in 1..EXECUTE_MAX_ATTEMPTS {
            progress = progress.after_sandbox_error().expect("retry");
            assert_eq!(progress.last_seq, 7, "lastSeq stays");
        }
        assert_eq!(progress.sandbox_errors, EXECUTE_MAX_ATTEMPTS as u32 - 1);
        assert_eq!(progress.after_sandbox_error(), None, "budget used up");
    }

    #[test]
    fn heartbeat_details_read_both_forms() {
        let read = |json: &str| match serde_json::from_str::<HeartbeatDetails>(json).unwrap() {
            HeartbeatDetails::Progress(p) => p,
            HeartbeatDetails::LastSeq(last_seq) => ExecuteProgress {
                last_seq,
                sandbox_errors: 0,
            },
        };
        assert_eq!(
            read(r#"{"lastSeq":5,"sandboxErrors":1}"#),
            ExecuteProgress {
                last_seq: 5,
                sandbox_errors: 1
            }
        );
        assert_eq!(read("5").last_seq, 5, "before T158: a bare lastSeq");
        assert_eq!(
            serde_json::to_string(&ExecuteProgress {
                last_seq: 5,
                sandbox_errors: 1
            })
            .unwrap(),
            r#"{"lastSeq":5,"sandboxErrors":1}"#
        );
    }
}
