//! Workflow tests for `agent-runtime.RunWorkflow` (T036).
//!
//! Source: specs/001-tracer-bullet/contracts/internal-contracts.md section 1 (workflow input,
//! query `state`, activities, "revokeRunToken always runs at the end"), data-model.md (Run
//! states `running`, `completed`, `stopped`, `failed`; `failed` covers provider, credential, and
//! sandbox errors) and research.md R11 (workflow tests with the SDK test environment).
//!
//! Approach: the real `RunWorkflow` from the crate runs on a Temporal CLI dev server that
//! `temporalio_sdk::testing::WorkflowEnvironment::start_local` starts per test. The Rust SDK has
//! no in-process time-skipping server, so a dev server is the SDK test environment. The worker
//! registers MOCK activities with the contract names (`issueRunToken`, `executeInSandbox`,
//! `deleteSandboxPod`, `revokeRunToken`, `reportState`) and the payload types of `agent_runtime::activities`. So the
//! tests check workflow logic only; shared counters record call order and count.
//!
//! Setup: `AGENT_RUNTIME_TEST_TEMPORAL` MUST name the Temporal CLI executable (a path), or be
//! `download` to let the SDK download and cache the default CLI version. No default: if the
//! variable is unset the tests fail with a message (no silent skip, so CI cannot pass without
//! running them).
//!
//! Assumptions for T038 (the workflow), because the contract does not fix them:
//! - The workflow maps an `executeInSandbox` failure (after retries) to the result
//!   `{ state: failed, failureReason }`; it does not fail the workflow. `failureReason` contains
//!   the activity error message (readable, no secrets).
//! - `executeInSandbox` uses a retry policy with `maximum_attempts = EXECUTE_MAX_ATTEMPTS` and
//!   `initial_interval = EXECUTE_RETRY_INITIAL_INTERVAL` (constants in `workflows::run`), so
//!   retry exhaustion takes about a second.
//! - `issueRunToken` failure is final: state `failed`, `executeInSandbox` never runs.
//! - `revokeRunToken(runId)` runs exactly once in every path that ends the workflow, also when
//!   `issueRunToken` fails (a token may exist if the response was lost; revoke is idempotent).
//! - The workflow calls `reportState` with the final state exactly once; the query `state`
//!   returns the same value as the workflow result.
//!
//! - `deleteSandboxPod(runId)` runs exactly once after `executeInSandbox`, whatever its outcome,
//!   and before `revokeRunToken` (T118). It does not run when `issueRunToken` fails (no pod). A
//!   failed delete does not change the run state.
//!
//! - `reportState` retries until it succeeds (T120): a control-api outage longer than the old
//!   limit of 5 attempts (about 8 s) still ends with the final state reported.
//!
//! - Worker loss (T158): the server allows `EXECUTE_MAX_ATTEMPTS + MAX_WORKER_LOSSES` attempts of
//!   `executeInSandbox` (patch marker `worker-loss-budget`). The activity counts its own sandbox
//!   errors in the heartbeat details ([`ExecuteProgress`]) and makes the last one non-retryable.
//!   The mock `executeInSandbox` applies the same rule, so retryable errors still end the run
//!   after `EXECUTE_MAX_ATTEMPTS` attempts. Worker loss itself is tested with the real activities
//!   in `worker_shutdown.rs`.
//!
//! - Total time bound (T167): `executeInSandbox` has a schedule-to-close timeout of
//!   `EXECUTE_SCHEDULE_TO_CLOSE` (patch marker `execute-time-bound`). A run that hits it is tested
//!   with short timeouts in `execute_bound.rs`.
//!
//! Out of scope here: the `stop` signal and cancellation (T060, `tests/integration/stop.rs`).
//! Until T038 lands these tests fail with "unimplemented: RunWorkflow (T038)".

// The `#[activities]` macro makes one associated constant per activity; the worker uses the
// activities by name only, so the constants look unused.
#![allow(dead_code)]

use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

use agent_runtime::{
    activities::{ExecuteInSandboxInput, ExecuteProgress, IssuedToken, ReportStateInput},
    workflows::run::{
        EXECUTE_HEARTBEAT_TIMEOUT, EXECUTE_MAX_ATTEMPTS, EXECUTE_RETRY_MAX_INTERVAL,
        EXECUTE_SCHEDULE_TO_CLOSE, EXECUTE_START_TO_CLOSE, EXECUTE_TIME_BOUND_PATCH,
        MAX_WORKER_LOSSES, RunInput, RunOutcome, RunState, RunWorkflow,
        SHORT_ACTIVITY_MAX_ATTEMPTS, WORKER_LOSS_BUDGET_PATCH,
    },
};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::Value;
use temporalio_client::{WorkflowGetResultOptions, WorkflowQueryOptions, WorkflowStartOptions};
use temporalio_macros::activities;
use temporalio_sdk::{
    ApplicationFailure, Runtime, Worker, WorkerOptions,
    activities::{ActivityContext, ActivityError},
    testing::{
        EphemeralExe, EphemeralExeVersion, LocalWorkflowEnvironmentOptions, WorkflowEnvironment,
    },
};

const RECORD_DIR_VAR: &str = "RECORD_HISTORY_DIR";
const ENV_VAR: &str = "AGENT_RUNTIME_TEST_TEMPORAL";
const RUN_ID: &str = "run-test-1";
const OWNER_ID: &str = "owner-test-1";
const PROMPT: &str = "say hello";
const SECRET_NAME: &str = "run-token-run-test-1";
const PROVIDER_REASON: &str = "provider error: upstream rejected the request";
const RESULT_TIMEOUT: Duration = Duration::from_secs(60);

/// How the mock `executeInSandbox` behaves.
#[derive(Clone, Copy)]
enum Execute {
    /// The runner printed `done`.
    Succeed,
    /// The runner printed an `error` line; the activity maps it to a non-retryable failure.
    ProviderError,
    /// A retryable failure on every attempt (e.g. the pod API is down).
    AlwaysRetryable,
}

/// Behaviour and counters of the mock activities, shared with the test body.
struct Calls {
    issue_fails: bool,
    execute: Execute,
    /// `deleteSandboxPod` fails non-retryably (e.g. the pod API rejects the delete).
    delete_fails: bool,
    /// `reportState` fails retryably until this much time has passed since its first attempt
    /// (control-api down). `None`: it succeeds at once.
    report_down_for: Option<Duration>,
    report_first_attempt: Mutex<Option<Instant>>,
    report_attempts: AtomicUsize,
    /// Ordered log of activity calls, e.g. `issueRunToken`, `executeInSandbox`.
    log: Mutex<Vec<String>>,
    execute_attempts: AtomicUsize,
    revoked_run_ids: Mutex<Vec<String>>,
    deleted_run_ids: Mutex<Vec<String>>,
    execute_inputs: Mutex<Vec<ExecuteInSandboxInput>>,
    reports: Mutex<Vec<ReportStateInput>>,
}

impl Calls {
    fn new(issue_fails: bool, execute: Execute) -> Arc<Self> {
        Self::build(issue_fails, execute, false, None)
    }

    fn with_failing_delete(execute: Execute) -> Arc<Self> {
        Self::build(false, execute, true, None)
    }

    fn with_control_api_down_for(down: Duration) -> Arc<Self> {
        Self::build(false, Execute::Succeed, false, Some(down))
    }

    fn build(
        issue_fails: bool,
        execute: Execute,
        delete_fails: bool,
        report_down_for: Option<Duration>,
    ) -> Arc<Self> {
        Arc::new(Self {
            issue_fails,
            execute,
            delete_fails,
            report_down_for,
            report_first_attempt: Mutex::new(None),
            report_attempts: AtomicUsize::new(0),
            log: Mutex::new(Vec::new()),
            execute_attempts: AtomicUsize::new(0),
            revoked_run_ids: Mutex::new(Vec::new()),
            deleted_run_ids: Mutex::new(Vec::new()),
            execute_inputs: Mutex::new(Vec::new()),
            reports: Mutex::new(Vec::new()),
        })
    }

    fn record(&self, name: &str) {
        self.log.lock().unwrap().push(name.to_owned());
    }

    fn count(&self, name: &str) -> usize {
        self.log
            .lock()
            .unwrap()
            .iter()
            .filter(|n| *n == name)
            .count()
    }

    fn position(&self, name: &str) -> Option<usize> {
        self.log.lock().unwrap().iter().position(|n| n == name)
    }

    fn last_position(&self, name: &str) -> Option<usize> {
        self.log.lock().unwrap().iter().rposition(|n| n == name)
    }

    /// `reportState` calls that carry a final state (anything but `running`).
    fn final_reports(&self) -> Vec<ReportStateInput> {
        self.reports
            .lock()
            .unwrap()
            .iter()
            .filter(|r| r.state != RunState::Running)
            .cloned()
            .collect()
    }
}

/// Mock activities with the contract names. The SDK owns this value; the test keeps `calls`.
struct MockActivities {
    calls: Arc<Calls>,
}

#[activities]
impl MockActivities {
    #[activity(name = "issueRunToken")]
    async fn issue_run_token(
        self: Arc<Self>,
        _ctx: ActivityContext,
        run_id: String,
    ) -> Result<IssuedToken, ActivityError> {
        assert_eq!(run_id, RUN_ID);
        self.calls.record("issueRunToken");
        if self.calls.issue_fails {
            return Err(ActivityError::application(
                ApplicationFailure::non_retryable("broker unavailable"),
            ));
        }
        Ok(IssuedToken {
            secret_name: SECRET_NAME.to_owned(),
        })
    }

    #[activity(name = "executeInSandbox")]
    async fn execute_in_sandbox(
        self: Arc<Self>,
        ctx: ActivityContext,
        input: ExecuteInSandboxInput,
    ) -> Result<(), ActivityError> {
        self.calls.record("executeInSandbox");
        self.calls.execute_attempts.fetch_add(1, Ordering::SeqCst);
        self.calls.execute_inputs.lock().unwrap().push(input);
        match self.calls.execute {
            Execute::Succeed => Ok(()),
            Execute::ProviderError => Err(ActivityError::application(
                ApplicationFailure::non_retryable(PROVIDER_REASON),
            )),
            // Same budget rule as the real activity (T158): the count of sandbox errors travels
            // in the heartbeat details that the failure carries to the next attempt.
            Execute::AlwaysRetryable => {
                let progress = ExecuteProgress::from_details(ctx.heartbeat_details());
                match progress.after_sandbox_error() {
                    Some(next) => {
                        ctx.record_heartbeat(next).await.expect("heartbeat");
                        Err(ActivityError::application(ApplicationFailure::new(
                            "sandbox API unavailable",
                        )))
                    }
                    None => Err(ActivityError::application(
                        ApplicationFailure::non_retryable("sandbox API unavailable"),
                    )),
                }
            }
        }
    }

    #[activity(name = "revokeRunToken")]
    async fn revoke_run_token(
        self: Arc<Self>,
        _ctx: ActivityContext,
        run_id: String,
    ) -> Result<(), ActivityError> {
        self.calls.record("revokeRunToken");
        self.calls.revoked_run_ids.lock().unwrap().push(run_id);
        Ok(())
    }

    #[activity(name = "deleteSandboxPod")]
    async fn delete_sandbox_pod(
        self: Arc<Self>,
        _ctx: ActivityContext,
        run_id: String,
    ) -> Result<(), ActivityError> {
        self.calls.record("deleteSandboxPod");
        self.calls.deleted_run_ids.lock().unwrap().push(run_id);
        if self.calls.delete_fails {
            return Err(ActivityError::application(
                ApplicationFailure::non_retryable("kubernetes rejected the pod delete (HTTP 403)"),
            ));
        }
        Ok(())
    }

    #[activity(name = "reportState")]
    async fn report_state(
        self: Arc<Self>,
        _ctx: ActivityContext,
        input: ReportStateInput,
    ) -> Result<(), ActivityError> {
        self.calls.report_attempts.fetch_add(1, Ordering::SeqCst);
        if let Some(down) = self.calls.report_down_for {
            let first = *self
                .calls
                .report_first_attempt
                .lock()
                .unwrap()
                .get_or_insert_with(Instant::now);
            if first.elapsed() < down {
                return Err(ActivityError::application(ApplicationFailure::new(
                    "control-api is not reachable",
                )));
            }
        }
        // Only a successful call counts as a report.
        self.calls.record("reportState");
        self.calls.reports.lock().unwrap().push(input);
        Ok(())
    }
}

/// Workflow result, the `state` query, and the history of the finished workflow.
struct Finished {
    result: RunOutcome,
    queried: RunOutcome,
    /// Temporal JSON of the history.
    history: serde_json::Value,
}

fn server_executable() -> EphemeralExe {
    let value = std::env::var(ENV_VAR).unwrap_or_else(|_| {
        panic!(
            "{ENV_VAR} is not set: set it to the path of the Temporal CLI executable, or to \
             `download` to let the SDK download the default CLI"
        )
    });
    if value == "download" {
        EphemeralExe::CachedDownload {
            version: EphemeralExeVersion::Default,
            dest_dir: None,
            ttl: None,
        }
    } else {
        EphemeralExe::ExistingPath(value)
    }
}

/// Start a dev server and a worker with the mock activities, run `RunWorkflow` once, and return the result.
async fn run_workflow(calls: &Arc<Calls>, case: &str) -> Finished {
    let env = WorkflowEnvironment::start_local(
        LocalWorkflowEnvironmentOptions::builder()
            .server_executable(server_executable())
            .startup_timeout(Duration::from_secs(30))
            .build(),
    )
    .await
    .expect("start the Temporal dev server");
    let client = env.client().clone();
    let task_queue = format!("agent-runtime-test-{}", std::process::id());

    let runtime = Runtime::from_current_tokio(Default::default()).expect("runtime");
    let options = WorkerOptions::new(task_queue.as_str())
        .register_workflow::<RunWorkflow>()
        .expect("register RunWorkflow")
        .register_activities(MockActivities {
            calls: calls.clone(),
        })
        .build();
    let mut worker = Worker::new(&runtime, client.clone(), options).expect("worker");
    let stop_worker = worker.shutdown_handle();

    let body = async {
        let handle = client
            .start_workflow(
                RunWorkflow::run,
                RunInput {
                    run_id: RUN_ID.to_owned(),
                    owner_id: OWNER_ID.to_owned(),
                    prompt: PROMPT.to_owned(),
                },
                WorkflowStartOptions::new(task_queue.as_str(), format!("run-{RUN_ID}")).build(),
            )
            .await
            .expect("start RunWorkflow");
        let result = tokio::time::timeout(
            RESULT_TIMEOUT,
            handle.get_result(WorkflowGetResultOptions::default()),
        )
        .await
        .expect("workflow result within the time limit")
        .expect("workflow completes with a result (a failed run is a result, not a failure)");
        let queried = handle
            .query(RunWorkflow::state, (), WorkflowQueryOptions::default())
            .await
            .expect("query state");
        let json = handle
            .fetch_history(Default::default())
            .to_json()
            .await
            .expect("fetch the workflow history as JSON");
        if let Some(dir) = record_dir() {
            std::fs::write(dir.join(format!("{case}.json")), &json).expect("write the history");
        }
        let history = serde_json::from_slice(&json).expect("history JSON");
        stop_worker();
        Finished {
            result,
            queried,
            history,
        }
    };
    let (finished, worker_result) = tokio::join!(body, worker.run());
    worker_result.expect("worker stops cleanly");
    env.shutdown().await.expect("stop the Temporal dev server");
    finished
}

/// Recording mode for T037/T038 replay histories: if `RECORD_HISTORY_DIR` is set, write the
/// workflow history as `<dir>/<case>.json` (Temporal JSON, the format `WorkflowHistory::from_json`
/// reads). Procedure: tests/replay/README.md.
fn record_dir() -> Option<std::path::PathBuf> {
    std::env::var(RECORD_DIR_VAR).ok().map(Into::into)
}

fn assert_before(calls: &Calls, first: &str, second: &str) {
    let a = calls
        .position(first)
        .unwrap_or_else(|| panic!("{first} was not called"));
    let b = calls
        .position(second)
        .unwrap_or_else(|| panic!("{second} was not called"));
    assert!(a < b, "{first} must run before {second}");
}

/// The token is revoked exactly once, for this run.
fn assert_revoked_once(calls: &Calls) {
    assert_eq!(
        calls.count("revokeRunToken"),
        1,
        "revokeRunToken call count"
    );
    assert_eq!(
        *calls.revoked_run_ids.lock().unwrap(),
        vec![RUN_ID.to_owned()]
    );
}

/// The pod is deleted exactly once, for this run, after the last `executeInSandbox` attempt
/// and before `revokeRunToken` (T118).
fn assert_pod_deleted_once(calls: &Calls) {
    assert_eq!(
        calls.count("deleteSandboxPod"),
        1,
        "deleteSandboxPod call count"
    );
    assert_eq!(
        *calls.deleted_run_ids.lock().unwrap(),
        vec![RUN_ID.to_owned()]
    );
    let execute = calls
        .last_position("executeInSandbox")
        .expect("executeInSandbox was called");
    let delete = calls.position("deleteSandboxPod").unwrap();
    assert!(
        execute < delete,
        "deleteSandboxPod must run after the last executeInSandbox attempt"
    );
    assert_before(calls, "deleteSandboxPod", "revokeRunToken");
}

/// Result, query, and the single final `reportState` agree; return the reason for `failed`.
fn assert_final(calls: &Calls, finished: &Finished, state: RunState) -> Option<String> {
    assert_eq!(finished.result.state, state);
    assert_eq!(
        finished.queried, finished.result,
        "query `state` equals the result"
    );
    let reports = calls.final_reports();
    assert_eq!(reports.len(), 1, "one final reportState call");
    assert_eq!(reports[0].run_id, RUN_ID);
    assert_eq!(reports[0].owner_id, OWNER_ID);
    assert_eq!(reports[0].state, state);
    assert_eq!(reports[0].failure_reason, finished.result.failure_reason);
    finished.result.failure_reason.clone()
}

/// A failure reason is readable and carries no credential (run token prefix `rtk_`).
fn assert_readable(reason: &str) {
    assert!(!reason.trim().is_empty(), "failure reason is empty");
    assert!(!reason.contains("rtk_"), "failure reason leaks a run token");
    for activity in [
        "issueRunToken",
        "executeInSandbox",
        "deleteSandboxPod",
        "revokeRunToken",
        "reportState",
    ] {
        assert!(
            !reason.contains(activity),
            "failure reason shows an activity name: {reason}"
        );
    }
    assert!(
        !reason.contains(SECRET_NAME),
        "failure reason leaks the secret name"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn happy_path_completes_and_revokes_the_token() {
    let calls = Calls::new(false, Execute::Succeed);
    let finished = run_workflow(&calls, "us1-happy").await;

    assert_eq!(assert_final(&calls, &finished, RunState::Completed), None);
    assert_eq!(calls.count("issueRunToken"), 1);
    assert_eq!(calls.count("executeInSandbox"), 1);
    assert_before(&calls, "issueRunToken", "executeInSandbox");
    assert_before(&calls, "executeInSandbox", "revokeRunToken");
    assert_pod_deleted_once(&calls);
    assert_revoked_once(&calls);
    let inputs = calls.execute_inputs.lock().unwrap();
    assert_eq!(
        inputs[0],
        ExecuteInSandboxInput {
            run_id: RUN_ID.to_owned(),
            owner_id: OWNER_ID.to_owned(),
            prompt: PROMPT.to_owned(),
            secret_name: SECRET_NAME.to_owned(),
        },
        "executeInSandbox gets the Secret name from issueRunToken and the workflow input"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn provider_failure_ends_failed_and_still_revokes() {
    let calls = Calls::new(false, Execute::ProviderError);
    let finished = run_workflow(&calls, "us1-provider-failure").await;

    let reason = assert_final(&calls, &finished, RunState::Failed).expect("failure reason");
    assert_readable(&reason);
    assert!(
        reason.contains(PROVIDER_REASON),
        "reason keeps the provider message: {reason}"
    );
    assert_eq!(
        calls.execute_attempts.load(Ordering::SeqCst),
        1,
        "a non-retryable error is not retried"
    );
    assert_before(&calls, "executeInSandbox", "revokeRunToken");
    assert_pod_deleted_once(&calls);
    assert_revoked_once(&calls);
}

#[tokio::test(flavor = "multi_thread")]
async fn exhausted_retries_end_failed_and_still_revoke() {
    let calls = Calls::new(false, Execute::AlwaysRetryable);
    let finished = run_workflow(&calls, "us1-retries-exhausted").await;

    let reason = assert_final(&calls, &finished, RunState::Failed).expect("failure reason");
    assert_readable(&reason);
    assert_eq!(
        calls.execute_attempts.load(Ordering::SeqCst),
        EXECUTE_MAX_ATTEMPTS as usize,
        "executeInSandbox runs until the retry policy is exhausted"
    );
    assert_before(&calls, "executeInSandbox", "revokeRunToken");
    // `executeInSandbox` keeps the pod on a retryable error; the workflow deletes it (T118).
    assert_pod_deleted_once(&calls);
    assert_revoked_once(&calls);
}

#[tokio::test(flavor = "multi_thread")]
async fn issue_token_failure_ends_failed_without_running_the_sandbox() {
    let calls = Calls::new(true, Execute::Succeed);
    let finished = run_workflow(&calls, "us1-issue-token-failure").await;

    let reason = assert_final(&calls, &finished, RunState::Failed).expect("failure reason");
    assert_readable(&reason);
    assert_eq!(
        calls.count("executeInSandbox"),
        0,
        "no sandbox without a token"
    );
    assert_eq!(calls.count("deleteSandboxPod"), 0, "no pod to delete");
    // Chosen rule: revoke runs once even here. The broker may have minted a token before the
    // failure was seen (lost response); revokeRunToken is idempotent (contract section 3).
    assert_before(&calls, "issueRunToken", "revokeRunToken");
    assert_revoked_once(&calls);
}

/// T118: the pod delete after the last attempt, recorded with the patch marker.
#[tokio::test(flavor = "multi_thread")]
async fn exhausted_retries_delete_the_pod_before_revoke() {
    let calls = Calls::new(false, Execute::AlwaysRetryable);
    let finished = run_workflow(&calls, "us1-pod-deleted-after-retries").await;

    let reason = assert_final(&calls, &finished, RunState::Failed).expect("failure reason");
    assert_readable(&reason);
    assert_pod_deleted_once(&calls);
    assert_revoked_once(&calls);
    assert_before(&calls, "revokeRunToken", "reportState");
}

/// T118: a failed pod delete does not change the run state; revoke and report still run.
#[tokio::test(flavor = "multi_thread")]
async fn a_failed_pod_delete_keeps_the_run_state() {
    let calls = Calls::with_failing_delete(Execute::Succeed);
    let finished = run_workflow(&calls, "us1-pod-delete-failure").await;

    assert_eq!(assert_final(&calls, &finished, RunState::Completed), None);
    assert_pod_deleted_once(&calls);
    assert_revoked_once(&calls);
}

/// T120: control-api is down longer than the old retry limit of `reportState` (5 attempts, about
/// 8 s). The workflow keeps retrying, and the final state still reaches control-api once.
#[tokio::test(flavor = "multi_thread")]
async fn report_state_retries_until_control_api_is_back() {
    let calls = Calls::with_control_api_down_for(Duration::from_secs(9));
    let finished = run_workflow(&calls, "us1-report-state-retried").await;

    assert_eq!(assert_final(&calls, &finished, RunState::Completed), None);
    let attempts = calls.report_attempts.load(Ordering::SeqCst);
    assert!(
        attempts > SHORT_ACTIVITY_MAX_ATTEMPTS as usize,
        "reportState retried past the short-activity limit: {attempts} attempts"
    );
    assert_revoked_once(&calls);
}

/// T158: the server leaves room for worker loss. With the patch marker, `executeInSandbox` may
/// run `EXECUTE_MAX_ATTEMPTS + MAX_WORKER_LOSSES` attempts; sandbox errors still end the run after
/// `EXECUTE_MAX_ATTEMPTS` attempts, because the activity counts them.
#[tokio::test(flavor = "multi_thread")]
async fn the_retry_policy_leaves_room_for_worker_loss() {
    let calls = Calls::new(false, Execute::AlwaysRetryable);
    let finished = run_workflow(&calls, "us4-sandbox-errors-with-worker-loss-budget").await;

    let reason = assert_final(&calls, &finished, RunState::Failed).expect("failure reason");
    assert_readable(&reason);
    assert_eq!(
        calls.execute_attempts.load(Ordering::SeqCst),
        EXECUTE_MAX_ATTEMPTS as usize,
        "sandbox errors use the budget of EXECUTE_MAX_ATTEMPTS"
    );
    let events = finished.history["events"].as_array().expect("events");
    // Patch markers: `core_patch` with the id in a base64 JSON payload.
    let patches: Vec<Value> = events
        .iter()
        .filter_map(|e| {
            e["attributes"]["MarkerRecordedEventAttributes"]["details"]["patch-data"]["payloads"][0]
                ["data"]
                .as_str()
        })
        .filter_map(|data| STANDARD.decode(data).ok())
        .filter_map(|bytes| serde_json::from_slice(&bytes).ok())
        .collect();
    assert!(
        patches.iter().any(|p| p["id"] == WORKER_LOSS_BUDGET_PATCH),
        "the history records the patch marker {WORKER_LOSS_BUDGET_PATCH}: {patches:?}"
    );
    let scheduled = events
        .iter()
        .map(|e| &e["attributes"]["ActivityTaskScheduledEventAttributes"])
        .find(|a| a["activity_type"]["name"] == "executeInSandbox")
        .expect("executeInSandbox scheduled");
    assert_eq!(
        scheduled["retry_policy"]["maximumAttempts"].as_i64(),
        Some(i64::from(EXECUTE_MAX_ATTEMPTS) + i64::from(MAX_WORKER_LOSSES)),
        "retry policy: {}",
        scheduled["retry_policy"]
    );
    assert_pod_deleted_once(&calls);
    assert_revoked_once(&calls);
}

/// Patch ids in the history: `core_patch` markers with the id in a base64 JSON payload.
fn patch_ids(history: &Value) -> Vec<String> {
    history["events"]
        .as_array()
        .expect("events")
        .iter()
        .filter_map(|e| {
            e["attributes"]["MarkerRecordedEventAttributes"]["details"]["patch-data"]["payloads"][0]
                ["data"]
                .as_str()
        })
        .filter_map(|data| STANDARD.decode(data).ok())
        .filter_map(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
        .filter_map(|p| p["id"].as_str().map(str::to_owned))
        .collect()
}

/// Temporal JSON of a duration, e.g. `3600.000000000s`.
fn json_duration(d: Duration) -> String {
    format!("{}.{:09}s", d.as_secs(), d.subsec_nanos())
}

/// T167: the server bounds the total time of `executeInSandbox` with the contract values.
#[tokio::test(flavor = "multi_thread")]
async fn the_total_time_of_execute_is_bounded() {
    let calls = Calls::new(false, Execute::Succeed);
    let finished = run_workflow(&calls, "us4-execute-time-bound").await;

    assert_eq!(assert_final(&calls, &finished, RunState::Completed), None);
    let patches = patch_ids(&finished.history);
    for id in [WORKER_LOSS_BUDGET_PATCH, EXECUTE_TIME_BOUND_PATCH] {
        assert!(patches.iter().any(|p| p == id), "patch {id}: {patches:?}");
    }
    let events = finished.history["events"].as_array().expect("events");
    let scheduled = events
        .iter()
        .map(|e| &e["attributes"]["ActivityTaskScheduledEventAttributes"])
        .find(|a| a["activity_type"]["name"] == "executeInSandbox")
        .expect("executeInSandbox scheduled");
    assert_eq!(
        scheduled["schedule_to_close_timeout"].as_str(),
        Some(json_duration(EXECUTE_SCHEDULE_TO_CLOSE).as_str()),
        "{scheduled}"
    );
    assert_eq!(
        scheduled["start_to_close_timeout"].as_str(),
        Some(json_duration(EXECUTE_START_TO_CLOSE).as_str())
    );
    assert_eq!(
        scheduled["heartbeat_timeout"].as_str(),
        Some(json_duration(EXECUTE_HEARTBEAT_TIMEOUT).as_str())
    );
    assert_eq!(
        scheduled["retry_policy"]["maximumInterval"].as_str(),
        Some(json_duration(EXECUTE_RETRY_MAX_INTERVAL).as_str())
    );
    assert_pod_deleted_once(&calls);
    assert_revoked_once(&calls);
}
