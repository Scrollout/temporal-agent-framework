//! `agent-runtime.RunWorkflow` (contract: contracts/internal-contracts.md section 1).
//!
//! Flow: issueRunToken, executeInSandbox, deleteSandboxPod, revokeRunToken, reportState. Any
//! activity failure ends the run `failed` (a result, not a workflow failure). The `stop` signal
//! belongs to T060.
use std::time::Duration;

use serde::{Deserialize, Serialize};
use temporalio_common::RetryPolicy;
use temporalio_macros::{workflow, workflow_methods};
use temporalio_sdk::{
    ActivityExecutionError, ActivityOptions, WorkflowContext, WorkflowContextView, WorkflowResult,
};

use crate::activities::{ExecuteInSandboxInput, ReportStateInput, RunActivities};

/// Workflow type name.
pub const WORKFLOW_TYPE: &str = "agent-runtime.RunWorkflow";

/// Retry policy of `executeInSandbox`: T038 MUST set `maximum_attempts` to this value and
/// `initial_interval` to this value (coefficient 2.0), so a retryable failure ends in
/// `failed` within a few seconds. The tests rely on both constants.
pub const EXECUTE_MAX_ATTEMPTS: i32 = 3;
pub const EXECUTE_RETRY_INITIAL_INTERVAL: Duration = Duration::from_millis(200);

/// `executeInSandbox` limit per attempt. The tracer bullet has no run duration limit in the
/// spec; 30 min bounds a stuck sandbox. T039+ MAY tighten it from configuration.
pub const EXECUTE_START_TO_CLOSE: Duration = Duration::from_secs(30 * 60);
/// `executeInSandbox` MUST heartbeat `lastSeq` at least this often. A dead worker is detected
/// after this time and the retry reattaches to the pod.
pub const EXECUTE_HEARTBEAT_TIMEOUT: Duration = Duration::from_secs(30);

/// Token, pod-delete and state activities are short API calls (broker, Kubernetes, control-api).
pub const SHORT_ACTIVITY_START_TO_CLOSE: Duration = Duration::from_secs(30);
/// Bounded retries for the token and pod-delete activities; all are idempotent. After this many
/// attempts the run ends `failed` (issue) or the failure is dropped (delete, revoke).
pub const SHORT_ACTIVITY_MAX_ATTEMPTS: u32 = 5;
const SHORT_ACTIVITY_RETRY_INITIAL_INTERVAL: Duration = Duration::from_millis(500);
/// Longest wait between two `reportState` attempts. `reportState` retries until it succeeds
/// (T120): control-api holds the run state users see, so a dropped report would leave the run
/// `running` there for good and hold a slot of the run limit (SC-001, FR-007b).
pub const REPORT_STATE_MAX_RETRY_INTERVAL: Duration = Duration::from_secs(60);

/// Patch marker of `deleteSandboxPod` (T118). Histories recorded before it replay without the
/// activity; new runs record the marker and delete the pod.
pub const DELETE_SANDBOX_POD_PATCH: &str = "delete-sandbox-pod";

/// Longest `failureReason` the workflow stores (characters).
pub const MAX_FAILURE_REASON_CHARS: usize = 500;
/// A word that contains one of these is replaced; credentials must never enter a reason.
const SECRET_MARKERS: [&str; 2] = ["rtk_", "sk-ant-"];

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

fn execute_options() -> ActivityOptions {
    ActivityOptions::with_start_to_close_timeout(EXECUTE_START_TO_CLOSE)
        .heartbeat_timeout(EXECUTE_HEARTBEAT_TIMEOUT)
        .retry_policy(
            RetryPolicy::builder()
                .initial_interval(EXECUTE_RETRY_INITIAL_INTERVAL)
                .backoff_coefficient(2.0)
                .maximum_attempts(EXECUTE_MAX_ATTEMPTS as u32)
                .build(),
        )
        .build()
}

fn short_options() -> ActivityOptions {
    ActivityOptions::with_start_to_close_timeout(SHORT_ACTIVITY_START_TO_CLOSE)
        .retry_policy(
            RetryPolicy::builder()
                .initial_interval(SHORT_ACTIVITY_RETRY_INITIAL_INTERVAL)
                .backoff_coefficient(2.0)
                .maximum_attempts(SHORT_ACTIVITY_MAX_ATTEMPTS)
                .build(),
        )
        .build()
}

/// `reportState`: same timeout and first interval as the short activities, but no attempt limit
/// (`maximum_attempts` 0 = unlimited). A non-retryable error (e.g. the run is unknown) still ends
/// the retries.
fn report_options() -> ActivityOptions {
    ActivityOptions::with_start_to_close_timeout(SHORT_ACTIVITY_START_TO_CLOSE)
        .retry_policy(
            RetryPolicy::builder()
                .initial_interval(SHORT_ACTIVITY_RETRY_INITIAL_INTERVAL)
                .backoff_coefficient(2.0)
                .maximum_interval(REPORT_STATE_MAX_RETRY_INTERVAL)
                .maximum_attempts(0)
                .build(),
        )
        .build()
}

/// User-facing text per activity. Reasons never show activity names (spec Edge cases).
const ISSUE_TOKEN_TEXT: &str = "The run could not get access to the model";
const EXECUTE_TEXT: &str = "The run failed in its sandbox";

/// Readable, bounded, secret-free reason from an activity failure.
fn failure_reason(what: &str, err: &ActivityExecutionError) -> String {
    let raw = match err {
        ActivityExecutionError::Failed(_) | ActivityExecutionError::Cancelled(_) => err
            .cause()
            .map(|c| c.failure().message.clone())
            .or_else(|| err.failure().map(|f| f.message.clone()))
            .unwrap_or_default(),
        other => other.to_string(),
    };
    sanitize_reason(what, &raw)
}

fn sanitize_reason(what: &str, raw: &str) -> String {
    let words: Vec<&str> = raw
        .split_whitespace()
        .map(|w| {
            if SECRET_MARKERS.iter().any(|m| w.contains(m)) {
                "[redacted]"
            } else {
                w
            }
        })
        .collect();
    let detail = words.join(" ");
    let text = if detail.is_empty() {
        what.to_owned()
    } else {
        format!("{what}: {detail}")
    };
    if text.chars().count() > MAX_FAILURE_REASON_CHARS {
        let cut: String = text.chars().take(MAX_FAILURE_REASON_CHARS - 3).collect();
        format!("{cut}...")
    } else {
        text
    }
}

#[workflow_methods]
impl RunWorkflow {
    #[run(name = "agent-runtime.RunWorkflow")]
    pub async fn run(
        ctx: &mut WorkflowContext<Self>,
        input: RunInput,
    ) -> WorkflowResult<RunOutcome> {
        let RunInput {
            run_id,
            owner_id,
            prompt,
        } = input;

        let issued = ctx
            .execute_activity(
                RunActivities::issue_run_token,
                run_id.clone(),
                short_options(),
            )
            .await;
        let outcome = match issued {
            Err(e) => RunOutcome {
                state: RunState::Failed,
                failure_reason: Some(failure_reason(ISSUE_TOKEN_TEXT, &e)),
            },
            Ok(token) => {
                let executed = ctx
                    .execute_activity(
                        RunActivities::execute_in_sandbox,
                        ExecuteInSandboxInput {
                            run_id: run_id.clone(),
                            owner_id: owner_id.clone(),
                            prompt,
                            secret_name: token.secret_name,
                        },
                        execute_options(),
                    )
                    .await;
                // Delete the pod once, whatever the outcome. `executeInSandbox` cannot delete it
                // when its retries end on a retryable error or a timeout. A failed delete does
                // not change the run state.
                if ctx.patched(DELETE_SANDBOX_POD_PATCH) {
                    let _ = ctx
                        .execute_activity(
                            RunActivities::delete_sandbox_pod,
                            run_id.clone(),
                            short_options(),
                        )
                        .await;
                }
                match executed {
                    Ok(()) => RunOutcome {
                        state: RunState::Completed,
                        failure_reason: None,
                    },
                    Err(e) => RunOutcome {
                        state: RunState::Failed,
                        failure_reason: Some(failure_reason(EXECUTE_TEXT, &e)),
                    },
                }
            }
        };
        let outcome_for_query = outcome.clone();
        ctx.state_mut(|w| w.outcome = outcome_for_query);

        // Always revoke, once. A failed revoke does not change the run state: the broker expires
        // the token on its own (contract section 3).
        let _ = ctx
            .execute_activity(
                RunActivities::revoke_run_token,
                run_id.clone(),
                short_options(),
            )
            .await;

        // Report the final state once. Retries until control-api accepts it (T120); only a
        // non-retryable error ends the retries, and then the result and the query still hold the
        // state.
        let _ = ctx
            .execute_activity(
                RunActivities::report_state,
                ReportStateInput {
                    run_id,
                    owner_id,
                    state: outcome.state,
                    failure_reason: outcome.failure_reason.clone(),
                },
                report_options(),
            )
            .await;
        Ok(outcome)
    }

    #[query]
    pub fn state(&self, _ctx: &WorkflowContextView) -> RunOutcome {
        self.outcome.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reason_redacts_credentials_and_truncates() {
        let r = sanitize_reason("x", "bad key sk-ant-abc and rtk_zzz here");
        assert_eq!(r, "x: bad key [redacted] and [redacted] here");
        let long = sanitize_reason("x", &"a ".repeat(1000));
        assert_eq!(long.chars().count(), MAX_FAILURE_REASON_CHARS);
        assert_eq!(sanitize_reason("x", ""), "x");
    }
}
