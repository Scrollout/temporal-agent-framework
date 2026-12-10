//! `agent-runtime.RunWorkflow` (contract: contracts/internal-contracts.md section 1).
//!
//! Flow: issueRunToken, executeInSandbox, deleteSandboxPod, revokeRunToken, reportState. Any
//! activity failure ends the run `failed` (a result, not a workflow failure).
//!
//! Signal `stop` (T062): cancels `executeInSandbox` and ends the run `stopped`. The workflow waits
//! until the activity has handled the cancellation (it stops forwarding, T063, and keeps the pod,
//! T153), so no chunk reaches control-api after `reportState(stopped)`. Then it deletes the pod
//! through `deleteSandboxPod`, revokes the token and reports as on every other path. A stop during `issueRunToken` skips the
//! sandbox. If `stop` is set when `executeInSandbox` ends (e.g. both in one workflow task, or the
//! activity ended because control-api answered `409` to a chunk batch after it stored the stop),
//! the run ends `stopped`, whatever the activity result (T124). A stop that the workflow sees
//! only after `executeInSandbox` ended changes nothing here.
//!
//! Time bound (T167): `executeInSandbox` ends at most `EXECUTE_SCHEDULE_TO_CLOSE` after it was
//! scheduled, all attempts included. Then the run ends `failed` and cleans up as on every path.
//!
//! Final state (T125): control-api holds the state users see. The `reportState` answer carries
//! the final state stored there; the result and the `state` query take it. So a stop stored in
//! control-api after `executeInSandbox` ended, but before `reportState`, gives `stopped` here
//! too. Without that answer (an older control-api, or a non-retryable report error) the
//! workflow's own state stands.
use std::pin::pin;
use std::sync::OnceLock;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use temporalio_common::RetryPolicy;
use temporalio_macros::{workflow, workflow_methods};
use temporalio_sdk::{
    ActivityCancellationType, ActivityCloseTimeouts, ActivityExecutionError, ActivityOptions,
    CancellableFuture, SyncWorkflowContext, TimeoutType, WorkflowContext, WorkflowContextView,
    WorkflowResult, workflows::select,
};

use crate::activities::{ExecuteInSandboxInput, ReportStateInput, RunActivities};

/// Workflow type name.
pub const WORKFLOW_TYPE: &str = "agent-runtime.RunWorkflow";

/// Budget of sandbox errors of `executeInSandbox`: the attempt with the third retryable sandbox
/// error ends the run `failed` ([`ExecuteProgress`](crate::activities::ExecuteProgress)). First
/// retry after `EXECUTE_RETRY_INITIAL_INTERVAL` (coefficient 2.0), so sandbox errors end the run
/// within a few seconds. Without the [`WORKER_LOSS_BUDGET_PATCH`] marker this is also the
/// attempt limit of the retry policy.
pub const EXECUTE_MAX_ATTEMPTS: i32 = 3;
pub const EXECUTE_RETRY_INITIAL_INTERVAL: Duration = Duration::from_millis(200);

/// `executeInSandbox` limit per attempt. The tracer bullet has no run duration limit in the
/// spec; 30 min bounds a stuck sandbox. A fixed value (contract section 1).
pub const EXECUTE_START_TO_CLOSE: Duration = Duration::from_secs(30 * 60);
/// `executeInSandbox` MUST heartbeat `lastSeq` at least this often. A dead worker is detected
/// after this time and the retry reattaches to the pod.
pub const EXECUTE_HEARTBEAT_TIMEOUT: Duration = Duration::from_secs(30);
/// Upper bound of the total time of `executeInSandbox`, all attempts and retry waits included
/// (schedule-to-close, T167). Since T158 a start-to-close timeout is a worker loss, so without
/// it a stuck run (it still heartbeats) and its pod could live 23 attempts of 30 min.
/// Value: one run of at most `EXECUTE_START_TO_CLOSE` (30 min), plus `MAX_WORKER_LOSSES`
/// losses of at most `EXECUTE_HEARTBEAT_TIMEOUT` + `EXECUTE_RETRY_MAX_INTERVAL` (50 s) each
/// (about 17 min), rounded up to 60 min. So worker losses never cut a healthy run.
pub const EXECUTE_SCHEDULE_TO_CLOSE: Duration = Duration::from_secs(60 * 60);
/// Longest wait between two `executeInSandbox` attempts: the server default (100 times the first
/// interval), set explicitly with the time bound (T167).
pub const EXECUTE_RETRY_MAX_INTERVAL: Duration = Duration::from_secs(20);

/// Timeouts of `executeInSandbox`. The worker uses [`ExecuteTimeouts::CONTRACT`]. Tests may set
/// shorter values once per process with [`override_execute_timeouts`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExecuteTimeouts {
    pub start_to_close: Duration,
    pub heartbeat: Duration,
    pub schedule_to_close: Duration,
}

impl ExecuteTimeouts {
    /// The contract values (section 1).
    pub const CONTRACT: Self = Self {
        start_to_close: EXECUTE_START_TO_CLOSE,
        heartbeat: EXECUTE_HEARTBEAT_TIMEOUT,
        schedule_to_close: EXECUTE_SCHEDULE_TO_CLOSE,
    };
}

static EXECUTE_TIMEOUTS: OnceLock<ExecuteTimeouts> = OnceLock::new();

/// Test hook: sets the `executeInSandbox` timeouts of this process, before the first workflow
/// task. The worker binary never calls it. Returns the value back if a value is already set.
pub fn override_execute_timeouts(timeouts: ExecuteTimeouts) -> Result<(), ExecuteTimeouts> {
    EXECUTE_TIMEOUTS.set(timeouts)
}

fn execute_timeouts() -> ExecuteTimeouts {
    EXECUTE_TIMEOUTS
        .get()
        .copied()
        .unwrap_or(ExecuteTimeouts::CONTRACT)
}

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

/// Worker losses one run can take: worker shutdowns, heartbeat timeouts and start-to-close
/// timeouts of `executeInSandbox` (T158). They do not use the budget of
/// [`EXECUTE_MAX_ATTEMPTS`] sandbox errors. A safety cap, so the retries end.
pub const MAX_WORKER_LOSSES: i32 = 20;

/// Patch marker of the worker-loss budget (T158). Histories recorded before it replay with the
/// old retry policy (`EXECUTE_MAX_ATTEMPTS` attempts in all).
pub const WORKER_LOSS_BUDGET_PATCH: &str = "worker-loss-budget";

/// Patch marker of the total time bound of `executeInSandbox` (T167). Histories recorded before
/// it replay without a schedule-to-close timeout.
pub const EXECUTE_TIME_BOUND_PATCH: &str = "execute-time-bound";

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
    /// Set by the `stop` signal.
    stop_requested: bool,
}

/// Options of `executeInSandbox`. With `worker_loss_budget` (T158) the server allows
/// `EXECUTE_MAX_ATTEMPTS + MAX_WORKER_LOSSES` attempts: the activity ends the retries itself
/// after `EXECUTE_MAX_ATTEMPTS` sandbox errors, and every other attempt end is a worker loss.
/// With `time_bound` (T167) the server also ends the activity `schedule_to_close` after it was
/// scheduled, whatever the attempt; the workflow then ends the run `failed`.
fn execute_options(worker_loss_budget: bool, time_bound: bool) -> ActivityOptions {
    let maximum_attempts = if worker_loss_budget {
        EXECUTE_MAX_ATTEMPTS + MAX_WORKER_LOSSES
    } else {
        EXECUTE_MAX_ATTEMPTS
    };
    let timeouts = execute_timeouts();
    let close_timeouts = if time_bound {
        ActivityCloseTimeouts::ScheduleAndStartToClose {
            start_to_close: timeouts.start_to_close,
            schedule_to_close: timeouts.schedule_to_close,
        }
    } else {
        ActivityCloseTimeouts::StartToClose(timeouts.start_to_close)
    };
    let retry = RetryPolicy::builder()
        .initial_interval(EXECUTE_RETRY_INITIAL_INTERVAL)
        .backoff_coefficient(2.0)
        .maximum_attempts(maximum_attempts as u32);
    let retry = if time_bound {
        retry.maximum_interval(EXECUTE_RETRY_MAX_INTERVAL).build()
    } else {
        retry.build()
    };
    ActivityOptions::with_close_timeouts(close_timeouts)
        .heartbeat_timeout(timeouts.heartbeat)
        // On `stop`, wait until the activity has stopped forwarding. The workflow deletes the pod.
        .cancellation_type(ActivityCancellationType::WaitCancellationCompleted)
        .retry_policy(retry)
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

/// Readable text for an activity timeout. The server text names the timeout type (e.g.
/// "activity ScheduleToClose timeout"); users never see it (T117, T167).
fn timeout_detail(timeout: TimeoutType, bound: Duration) -> String {
    match timeout {
        TimeoutType::ScheduleToClose => {
            format!(
                "the run reached its time limit of {}",
                readable_duration(bound)
            )
        }
        _ => "the sandbox stopped responding".to_owned(),
    }
}

/// E.g. `60 min`, `90 s`.
fn readable_duration(d: Duration) -> String {
    let secs = d.as_secs();
    if secs >= 60 && secs.is_multiple_of(60) {
        format!("{} min", secs / 60)
    } else {
        format!("{secs} s")
    }
}

/// Readable, bounded, secret-free reason from an activity failure.
fn failure_reason(what: &str, err: &ActivityExecutionError) -> String {
    if let Some(timeout) = err.as_timeout() {
        let detail = timeout_detail(timeout.timeout_type(), execute_timeouts().schedule_to_close);
        return sanitize_reason(what, &detail);
    }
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
            // Stopped while the token was issued: no sandbox, no pod to delete.
            Ok(_) if ctx.state(|w| w.stop_requested) => RunOutcome {
                state: RunState::Stopped,
                failure_reason: None,
            },
            Ok(token) => {
                let worker_loss_budget = ctx.patched(WORKER_LOSS_BUDGET_PATCH);
                let time_bound = ctx.patched(EXECUTE_TIME_BOUND_PATCH);
                // `None`: `stop` arrived first and the activity has handled the cancellation.
                let executed = {
                    let mut execute = pin!(ctx.execute_activity(
                        RunActivities::execute_in_sandbox,
                        ExecuteInSandboxInput {
                            run_id: run_id.clone(),
                            owner_id: owner_id.clone(),
                            prompt,
                            secret_name: token.secret_name,
                        },
                        execute_options(worker_loss_budget, time_bound),
                    ));
                    let mut stop = pin!(ctx.wait_condition(|w| w.stop_requested));
                    // Biased: if the activity ended in the same task as the stop, its branch runs;
                    // the stop still decides the outcome below (T124).
                    select! {
                        result = execute.as_mut() => Some(result),
                        _ = stop.as_mut() => {
                            execute.cancel();
                            // Its result (cancelled, or an end that raced the stop) is not used.
                            let _ = execute.as_mut().await;
                            None
                        }
                    }
                };
                // T124: a stop that is set when the activity ends wins over its result.
                let stopped = ctx.state(|w| w.stop_requested);
                // Delete the pod once, whatever the outcome. This is the only pod delete (T159):
                // `executeInSandbox` never deletes it, because an old attempt can end while its
                // retry still follows the pod. So the pod lives until here (SC-008). A failed
                // delete does not change the run state. Histories without the marker (runs
                // started before T118) have no delete here.
                if ctx.patched(DELETE_SANDBOX_POD_PATCH) {
                    let _ = ctx
                        .execute_activity(
                            RunActivities::delete_sandbox_pod,
                            run_id.clone(),
                            short_options(),
                        )
                        .await;
                }
                // `None`: stopped (the stop cancelled the activity, or was set when it ended).
                match executed.filter(|_| !stopped) {
                    None => RunOutcome {
                        state: RunState::Stopped,
                        failure_reason: None,
                    },
                    Some(Ok(())) => RunOutcome {
                        state: RunState::Completed,
                        failure_reason: None,
                    },
                    Some(Err(e)) => RunOutcome {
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
        // state. The answer is the final state that control-api holds (T125); it wins.
        let reported = ctx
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
        let outcome = match reported {
            Ok(Some(stored)) if stored.state != RunState::Running => stored,
            _ => outcome,
        };
        let outcome_for_query = outcome.clone();
        ctx.state_mut(|w| w.outcome = outcome_for_query);
        Ok(outcome)
    }

    /// `stop`: no payload. Ends a running run `stopped`; on a run that has ended it changes nothing.
    #[signal(name = "stop")]
    pub fn stop(&mut self, _ctx: &mut SyncWorkflowContext<Self>) {
        self.stop_requested = true;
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

    #[test]
    fn timeouts_have_readable_reasons() {
        assert_eq!(
            timeout_detail(TimeoutType::ScheduleToClose, EXECUTE_SCHEDULE_TO_CLOSE),
            "the run reached its time limit of 60 min"
        );
        assert_eq!(readable_duration(Duration::from_secs(5)), "5 s");
        for t in [TimeoutType::StartToClose, TimeoutType::Heartbeat] {
            assert_eq!(
                timeout_detail(t, EXECUTE_SCHEDULE_TO_CLOSE),
                "the sandbox stopped responding"
            );
        }
    }

    /// T167: worker losses never cut a healthy run. The bound holds one full run plus the
    /// longest time that `MAX_WORKER_LOSSES` losses can add (heartbeat timeout plus retry wait).
    #[test]
    fn the_time_bound_leaves_room_for_worker_losses() {
        let per_loss = EXECUTE_HEARTBEAT_TIMEOUT + EXECUTE_RETRY_MAX_INTERVAL;
        let needed = EXECUTE_START_TO_CLOSE + per_loss * MAX_WORKER_LOSSES as u32;
        assert!(
            EXECUTE_SCHEDULE_TO_CLOSE >= needed,
            "{EXECUTE_SCHEDULE_TO_CLOSE:?} < {needed:?}"
        );
        assert_eq!(
            ExecuteTimeouts::CONTRACT.schedule_to_close,
            EXECUTE_SCHEDULE_TO_CLOSE
        );
    }
}
