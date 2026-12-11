//! Temporal side of `POST /v1/runs` (T055) and `POST /v1/runs/{id}/stop` (T064): starts and
//! signals `agent-runtime.RunWorkflow` (contracts/internal-contracts.md §1).
//!
//! - Task queue `<prefix>.runs`; the prefix is the one agent-runtime polls (configuration).
//! - Workflow ID `run-<runId>`; a second start of the same ID is a success (idempotent).
//! - A failed start is [`StartError::Rejected`] (Temporal refused it; no workflow exists) or
//!   [`StartError::Unknown`] (timeout or no definite answer; the workflow may exist), T203.
//! - Input `{ runId, ownerId, prompt }` as JSON.
//! - Signal `stop` with no payload. A workflow that does not exist or is closed is
//!   [`Stopped::NotRunning`], not an error.
//! - Describe (T183): the status of `run-<runId>`; a closed workflow gives its result
//!   `{ state, failureReason? }`, or `failed` with a readable reason if it has no result.
//!
//! Errors never hold the prompt.

use std::time::Duration;

use temporalio_client::errors::{
    WorkflowGetResultError, WorkflowInteractionError, WorkflowStartError,
};
use temporalio_client::tonic;
use temporalio_client::{
    Client, WorkflowDescribeOptions, WorkflowExecutionStatus, WorkflowGetResultOptions,
    WorkflowIdReusePolicy, WorkflowSignalOptions, WorkflowStartOptions,
};
use temporalio_common::{HasWorkflowDefinition, SignalDefinition, WorkflowDefinition};

use crate::health::{CHECK_TIMEOUT, DependencyStatus, HealthFuture, TemporalHealth};
use crate::store::{FinalState, RunState};
use crate::{
    DescribeFuture, RunWorkflowInput, StartError, StartFuture, Started, StopFuture, Stopped,
    WorkflowStarter, WorkflowStatus,
};

/// Workflow type name, owned by agent-runtime.
pub const WORKFLOW_TYPE: &str = "agent-runtime.RunWorkflow";
/// Suffix of the task queue name: `<prefix>.runs`.
pub const TASK_QUEUE_SUFFIX: &str = "runs";
/// Name of the stop signal of the run workflow.
pub const STOP_SIGNAL: &str = "stop";

/// Upper bounds of the Temporal calls (T193: from configuration, `CONTROL_API_*_TIMEOUT_SECS`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TemporalTimeouts {
    /// One start call, so `POST /v1/runs` never hangs on an unavailable Temporal. A start that
    /// takes longer has an unknown outcome (T203): the run stays `running` and the reconciler
    /// resolves it.
    pub start: Duration,
    /// One stop signal call, so `POST /v1/runs/{id}/stop` never hangs.
    pub stop: Duration,
    /// One describe (and result read) of a run workflow, so a reconcile pass never hangs on an
    /// unavailable Temporal.
    pub describe: Duration,
}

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
    timeouts: TemporalTimeouts,
}

impl TemporalStarter {
    /// `task_queue_prefix` is the agent-runtime prefix; the queue is `<prefix>.runs`.
    pub fn new(client: Client, task_queue_prefix: &str, timeouts: TemporalTimeouts) -> Self {
        Self {
            client,
            task_queue: task_queue_name(task_queue_prefix),
            timeouts,
        }
    }

    async fn start(&self, input: RunWorkflowInput) -> Result<Started, StartError> {
        let id = workflow_id(&input.run_id);
        let options = WorkflowStartOptions::new(self.task_queue.as_str(), id.as_str())
            // A run ID is never used twice: a second run of the same ID would duplicate output.
            .id_reuse_policy(WorkflowIdReusePolicy::RejectDuplicate)
            .build();
        let start = self.client.start_workflow(RunWorkflowType, input, options);
        match tokio::time::timeout(self.timeouts.start, start).await {
            Ok(Ok(_)) => Ok(Started::New),
            Ok(Err(WorkflowStartError::AlreadyStarted { .. })) => Ok(Started::Existing),
            // Never sent: no workflow exists.
            Ok(Err(WorkflowStartError::PayloadConversion(_))) => Err(StartError::Rejected(
                "cannot encode the workflow input".to_owned(),
            )),
            Ok(Err(WorkflowStartError::Rpc(status))) => Err(start_error_of_status(&status)),
            // The error enum is non-exhaustive; its text holds no input. A variant this
            // client does not know gives no definite answer.
            Ok(Err(other)) => Err(StartError::Unknown(format!(
                "Temporal start failed: {other}"
            ))),
            // The request may have reached Temporal and started the workflow (T203).
            Err(_) => Err(StartError::Unknown(format!(
                "Temporal did not answer within {} s",
                self.timeouts.start.as_secs()
            ))),
        }
    }

    async fn stop(&self, run_id: String) -> Result<Stopped, String> {
        let handle = self
            .client
            .get_workflow_handle::<RunWorkflowType>(workflow_id(&run_id));
        let signal = handle.signal(StopSignal, (), WorkflowSignalOptions::default());
        match tokio::time::timeout(self.timeouts.stop, signal).await {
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
                self.timeouts.stop.as_secs()
            )),
        }
    }
}

impl TemporalStarter {
    async fn describe(&self, run_id: String) -> Result<WorkflowStatus, String> {
        match tokio::time::timeout(self.timeouts.describe, self.describe_unbounded(run_id)).await {
            Ok(result) => result,
            Err(_) => Err(format!(
                "Temporal did not answer within {} s",
                self.timeouts.describe.as_secs()
            )),
        }
    }

    async fn describe_unbounded(&self, run_id: String) -> Result<WorkflowStatus, String> {
        let handle = self
            .client
            .get_workflow_handle::<RunWorkflowType>(workflow_id(&run_id));
        let status = match handle.describe(WorkflowDescribeOptions::default()).await {
            Ok(description) => description.status(),
            Err(WorkflowInteractionError::NotFound(_)) => return Ok(WorkflowStatus::NotFound),
            Err(WorkflowInteractionError::Rpc(status)) => {
                return Err(format!(
                    "Temporal rejected the describe: {:?}: {}",
                    status.code(),
                    status.message()
                ));
            }
            // The error enum is non-exhaustive; its text holds no prompt.
            Err(other) => return Err(format!("Temporal describe failed: {other}")),
        };
        let ended = |how: &str| {
            Ok(WorkflowStatus::Closed(FinalState::Failed {
                reason: Some(ended_without_state(how)),
            }))
        };
        match status {
            WorkflowExecutionStatus::Completed => {
                match handle.get_result(WorkflowGetResultOptions::default()).await {
                    Ok(result) => Ok(WorkflowStatus::Closed(final_state_of_result(&result))),
                    Err(WorkflowGetResultError::PayloadConversion(_)) => {
                        ended("completed with a result that is not readable")
                    }
                    // The error enum is non-exhaustive; its text holds no prompt.
                    Err(other) => Err(format!("Temporal result read failed: {other}")),
                }
            }
            WorkflowExecutionStatus::Failed => ended("failed"),
            WorkflowExecutionStatus::TimedOut => ended("timed out"),
            WorkflowExecutionStatus::Canceled => ended("was canceled"),
            WorkflowExecutionStatus::Terminated => ended("was terminated"),
            // Running, paused, continued as new (the latest run is described), or a status
            // this client does not know: not closed for good, leave the run alone.
            _ => Ok(WorkflowStatus::Running),
        }
    }
}

/// Classifies a start that Temporal answered with an error status (T203).
///
/// Rejected: codes that say the server refused the request and created no execution (bad
/// input, unknown namespace, no permission, precondition, rate limit, not implemented).
/// Unknown: every other code, e.g. `Unavailable`, `DeadlineExceeded`, `Cancelled`,
/// `Internal`, `Unknown`, `Aborted`: the request may have reached the server and started
/// the workflow. The reconciler resolves an unknown start.
fn start_error_of_status(status: &tonic::Status) -> StartError {
    use tonic::Code;
    let text = format!("{:?}: {}", status.code(), status.message());
    match status.code() {
        Code::InvalidArgument
        | Code::NotFound
        | Code::PermissionDenied
        | Code::Unauthenticated
        | Code::FailedPrecondition
        | Code::OutOfRange
        | Code::Unimplemented
        | Code::ResourceExhausted => {
            StartError::Rejected(format!("Temporal rejected the start: {text}"))
        }
        _ => StartError::Unknown(format!("Temporal start gave no definite answer: {text}")),
    }
}

/// Readable reason of a run whose workflow ended without a usable result.
fn ended_without_state(how: &str) -> String {
    format!("The run's workflow {how} before the run got its final state. Start a new run.")
}

/// The final state in the workflow result `{ state, failureReason? }`
/// (contracts/internal-contracts.md §1). A result without a final state gives `failed`.
pub fn final_state_of_result(result: &serde_json::Value) -> FinalState {
    let reason = result
        .get("failureReason")
        .and_then(serde_json::Value::as_str)
        .filter(|r| !r.trim().is_empty());
    let state = result
        .get("state")
        .and_then(serde_json::Value::as_str)
        .and_then(RunState::parse);
    match (state, reason) {
        (Some(RunState::Completed), _) => FinalState::Completed,
        (Some(RunState::Stopped), _) => FinalState::Stopped,
        (Some(RunState::Failed), Some(reason)) => FinalState::Failed {
            reason: Some(reason.to_owned()),
        },
        (Some(RunState::Failed), None) => FinalState::Failed {
            reason: Some(ended_without_state("failed")),
        },
        (Some(RunState::Running) | None, _) => FinalState::Failed {
            reason: Some(ended_without_state("completed without a final state")),
        },
    }
}

impl WorkflowStarter for TemporalStarter {
    fn start_run(&self, input: RunWorkflowInput) -> StartFuture<'_> {
        Box::pin(self.start(input))
    }

    fn stop_run(&self, run_id: String) -> StopFuture<'_> {
        Box::pin(self.stop(run_id))
    }

    fn describe_run(&self, run_id: String) -> DescribeFuture<'_> {
        Box::pin(self.describe(run_id))
    }
}

/// Temporal side of `GET /internal/v1/health` (spec 002, data-model.md "DependencyHealth"):
/// a describe call on the namespace, and a describe call on the run task queue
/// `<prefix>.runs` that must show at least one poller (agent-runtime has no HTTP listener).
/// Each call is bounded by [`CHECK_TIMEOUT`]. Raw gRPC calls: the client has no typed method.
pub struct TemporalHealthCheck {
    client: Client,
    namespace: String,
    task_queue: String,
}

impl TemporalHealthCheck {
    /// `task_queue_prefix` is the agent-runtime prefix; the queue is `<prefix>.runs`.
    pub fn new(client: Client, namespace: &str, task_queue_prefix: &str) -> Self {
        Self {
            client,
            namespace: namespace.to_owned(),
            task_queue: task_queue_name(task_queue_prefix),
        }
    }

    async fn namespace_status(&self) -> DependencyStatus {
        use temporalio_common::protos::temporal::api::workflowservice::v1::DescribeNamespaceRequest;
        let mut service = self.client.connection().workflow_service();
        let request = DescribeNamespaceRequest {
            namespace: self.namespace.clone(),
            ..Default::default()
        };
        let call = service.describe_namespace(tonic::Request::new(request));
        match tokio::time::timeout(CHECK_TIMEOUT, call).await {
            Ok(Ok(_)) => DependencyStatus::Ok,
            Ok(Err(_)) => DependencyStatus::Unreachable,
            Err(_) => DependencyStatus::Timeout,
        }
    }

    async fn worker_status(&self) -> DependencyStatus {
        use temporalio_common::protos::temporal::api::enums::v1::{TaskQueueKind, TaskQueueType};
        use temporalio_common::protos::temporal::api::taskqueue::v1::TaskQueue;
        use temporalio_common::protos::temporal::api::workflowservice::v1::DescribeTaskQueueRequest;
        let mut service = self.client.connection().workflow_service();
        let request = DescribeTaskQueueRequest {
            namespace: self.namespace.clone(),
            task_queue: Some(TaskQueue {
                name: self.task_queue.clone(),
                kind: TaskQueueKind::Normal as i32,
                ..Default::default()
            }),
            task_queue_type: TaskQueueType::Workflow as i32,
            ..Default::default()
        };
        let call = service.describe_task_queue(tonic::Request::new(request));
        match tokio::time::timeout(CHECK_TIMEOUT, call).await {
            Ok(Ok(response)) if !response.get_ref().pollers.is_empty() => DependencyStatus::Ok,
            // No poller: no agent-runtime worker serves the run task queue.
            Ok(_) => DependencyStatus::Unreachable,
            Err(_) => DependencyStatus::Timeout,
        }
    }
}

impl TemporalHealth for TemporalHealthCheck {
    fn temporal(&self) -> HealthFuture<'_> {
        Box::pin(self.namespace_status())
    }

    fn worker(&self) -> HealthFuture<'_> {
        Box::pin(self.worker_status())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// T203: only a status that says the server refused the start is a rejection.
    #[test]
    fn start_error_of_a_status_is_rejected_only_if_the_server_refused() {
        use tonic::Code;
        for code in [
            Code::InvalidArgument,
            Code::NotFound,
            Code::PermissionDenied,
            Code::Unauthenticated,
            Code::FailedPrecondition,
            Code::OutOfRange,
            Code::Unimplemented,
            Code::ResourceExhausted,
        ] {
            assert!(
                matches!(
                    start_error_of_status(&tonic::Status::new(code, "no")),
                    StartError::Rejected(_)
                ),
                "{code:?}"
            );
        }
        for code in [
            Code::Ok,
            Code::Cancelled,
            Code::Unknown,
            Code::DeadlineExceeded,
            Code::AlreadyExists,
            Code::Aborted,
            Code::Internal,
            Code::Unavailable,
            Code::DataLoss,
        ] {
            assert!(
                matches!(
                    start_error_of_status(&tonic::Status::new(code, "no")),
                    StartError::Unknown(_)
                ),
                "{code:?}"
            );
        }
    }

    #[test]
    fn names_follow_the_contract() {
        assert_eq!(task_queue_name("agent-runtime"), "agent-runtime.runs");
        assert_eq!(workflow_id("0193a5b2"), "run-0193a5b2");
        assert_eq!(RunWorkflowType.name(), "agent-runtime.RunWorkflow");
        assert_eq!(StopSignal.name(), "stop");
    }

    #[test]
    fn a_workflow_result_gives_the_final_state() {
        use serde_json::json;
        assert_eq!(
            final_state_of_result(&json!({"state": "completed"})),
            FinalState::Completed
        );
        assert_eq!(
            final_state_of_result(&json!({"state": "stopped"})),
            FinalState::Stopped
        );
        assert_eq!(
            final_state_of_result(&json!({"state": "failed", "failureReason": "Renew it."})),
            FinalState::Failed {
                reason: Some("Renew it.".into())
            }
        );
        for odd in [
            json!({"state": "running"}),
            json!({"state": "failed"}),
            json!(null),
            json!("completed"),
        ] {
            assert!(
                matches!(
                    final_state_of_result(&odd),
                    FinalState::Failed { reason: Some(_) }
                ),
                "{odd}"
            );
        }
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
