//! Workflow tests for the total time bound of `executeInSandbox` (T167).
//!
//! Source: specs/001-tracer-bullet/contracts/internal-contracts.md section 1 ("Timeouts and
//! retries") and section 4 ("Answer length"); FR-010, SC-001, SC-008.
//!
//! Problem: a start-to-close timeout is a worker loss (T158), so the retry policy allows
//! `EXECUTE_MAX_ATTEMPTS + MAX_WORKER_LOSSES` attempts of 30 min each. A stuck log follow keeps
//! its heartbeat, so the run and its pod could live about 11.5 h.
//!
//! Approach: the real `RunWorkflow` runs on a Temporal CLI dev server, as in `run_workflow.rs`,
//! with mock activities. The dev server has no time skipping, so this test binary sets short
//! `executeInSandbox` timeouts once per process (`override_execute_timeouts`). Every test in
//! this binary uses them. The contract values are checked in `run_workflow.rs`.
//!
//! Cases:
//! - Every attempt hangs and heartbeats. Each attempt ends with a start-to-close timeout (a worker
//!   loss). The run MUST end `failed` within the bound, with a readable reason. The pod is
//!   deleted, the token revoked, and control-api gets `failed`.
//! - The first two attempts hang, the third succeeds (a healthy run with worker losses). The
//!   run MUST end `completed`: the bound does not cut it.
//!
//! Setup: `AGENT_RUNTIME_TEST_TEMPORAL` (see `run_workflow.rs`).

// The `#[activities]` macro makes one associated constant per activity.
#![allow(dead_code)]

use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

use agent_runtime::{
    activities::{ExecuteInSandboxInput, IssuedToken, ReportStateInput},
    workflows::run::{
        EXECUTE_TIME_BOUND_PATCH, ExecuteTimeouts, RunInput, RunOutcome, RunState, RunWorkflow,
        override_execute_timeouts,
    },
};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::Value;
use temporalio_client::{WorkflowGetResultOptions, WorkflowStartOptions};
use temporalio_macros::activities;
use temporalio_sdk::{
    Runtime, Worker, WorkerOptions,
    activities::{ActivityContext, ActivityError},
    testing::{
        EphemeralExe, EphemeralExeVersion, LocalWorkflowEnvironmentOptions, WorkflowEnvironment,
    },
};

const ENV_VAR: &str = "AGENT_RUNTIME_TEST_TEMPORAL";
/// Recording mode (tests/replay/README.md): writes `us4-execute-time-limit-reached.json`.
const RECORD_DIR_VAR: &str = "RECORD_HISTORY_DIR";
const RUN_ID: &str = "run-bound-1";
const OWNER_ID: &str = "owner-bound-1";
const SECRET_NAME: &str = "run-token-run-bound-1";

/// Short timeouts of this test binary. Start-to-close is far below the bound, so several
/// attempts time out before the bound ends the run.
const TIMEOUTS: ExecuteTimeouts = ExecuteTimeouts {
    start_to_close: Duration::from_secs(1),
    heartbeat: Duration::from_millis(500),
    schedule_to_close: Duration::from_secs(5),
};
const HEARTBEAT_EVERY: Duration = Duration::from_millis(100);
/// Slack for server timers, the pod delete, the revoke and the report.
const SLACK: Duration = Duration::from_secs(5);
/// Longest wait for the result. Without a bound, 23 attempts take minutes.
const RESULT_TIMEOUT: Duration = Duration::from_secs(20);

fn set_timeouts() {
    // All tests set the same value; the first one wins.
    let _ = override_execute_timeouts(TIMEOUTS);
    assert_eq!(
        override_execute_timeouts(TIMEOUTS),
        Err(TIMEOUTS),
        "the timeouts of this binary"
    );
}

struct Calls {
    /// Attempts that hang (heartbeat until cancelled) before one succeeds. `usize::MAX`: all.
    hanging_attempts: usize,
    execute_attempts: AtomicUsize,
    log: Mutex<Vec<String>>,
    reports: Mutex<Vec<ReportStateInput>>,
}

impl Calls {
    fn new(hanging_attempts: usize) -> Arc<Self> {
        Arc::new(Self {
            hanging_attempts,
            execute_attempts: AtomicUsize::new(0),
            log: Mutex::new(Vec::new()),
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

    fn position(&self, name: &str) -> usize {
        let log = self.log.lock().unwrap();
        log.iter()
            .position(|n| n == name)
            .unwrap_or_else(|| panic!("{name} was not called: {log:?}"))
    }

    fn last_position(&self, name: &str) -> usize {
        let log = self.log.lock().unwrap();
        log.iter()
            .rposition(|n| n == name)
            .unwrap_or_else(|| panic!("{name} was not called: {log:?}"))
    }
}

struct MockActivities {
    calls: Arc<Calls>,
}

#[activities]
impl MockActivities {
    #[activity(name = "issueRunToken")]
    async fn issue_run_token(
        self: Arc<Self>,
        _ctx: ActivityContext,
        _run_id: String,
    ) -> Result<IssuedToken, ActivityError> {
        self.calls.record("issueRunToken");
        Ok(IssuedToken {
            secret_name: SECRET_NAME.to_owned(),
        })
    }

    /// A stuck log follow: it heartbeats, so only a close timeout ends the attempt.
    #[activity(name = "executeInSandbox")]
    async fn execute_in_sandbox(
        self: Arc<Self>,
        ctx: ActivityContext,
        _input: ExecuteInSandboxInput,
    ) -> Result<(), ActivityError> {
        self.calls.record("executeInSandbox");
        let attempt = self.calls.execute_attempts.fetch_add(1, Ordering::SeqCst) + 1;
        if attempt > self.calls.hanging_attempts {
            return Ok(());
        }
        loop {
            tokio::select! {
                _ = ctx.cancelled() => return Err(ActivityError::cancelled()),
                _ = tokio::time::sleep(HEARTBEAT_EVERY) => {
                    let _ = ctx.record_heartbeat(serde_json::json!({ "lastSeq": 0 })).await;
                }
            }
        }
    }

    #[activity(name = "deleteSandboxPod")]
    async fn delete_sandbox_pod(
        self: Arc<Self>,
        _ctx: ActivityContext,
        _run_id: String,
    ) -> Result<(), ActivityError> {
        self.calls.record("deleteSandboxPod");
        Ok(())
    }

    #[activity(name = "revokeRunToken")]
    async fn revoke_run_token(
        self: Arc<Self>,
        _ctx: ActivityContext,
        _run_id: String,
    ) -> Result<(), ActivityError> {
        self.calls.record("revokeRunToken");
        Ok(())
    }

    #[activity(name = "reportState")]
    async fn report_state(
        self: Arc<Self>,
        _ctx: ActivityContext,
        input: ReportStateInput,
    ) -> Result<(), ActivityError> {
        self.calls.record("reportState");
        self.calls.reports.lock().unwrap().push(input);
        Ok(())
    }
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

struct Finished {
    result: RunOutcome,
    /// From the start of the workflow to its result.
    elapsed: Duration,
    history: Value,
    /// Temporal JSON of the history.
    json: Vec<u8>,
}

async fn run_workflow(calls: &Arc<Calls>, workflow_id: &str) -> Finished {
    set_timeouts();
    let env = WorkflowEnvironment::start_local(
        LocalWorkflowEnvironmentOptions::builder()
            .server_executable(server_executable())
            .startup_timeout(Duration::from_secs(30))
            .build(),
    )
    .await
    .expect("start the Temporal dev server");
    let client = env.client().clone();
    let task_queue = format!("agent-runtime-bound-{workflow_id}-{}", std::process::id());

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
        let started = Instant::now();
        let handle = client
            .start_workflow(
                RunWorkflow::run,
                RunInput {
                    run_id: RUN_ID.to_owned(),
                    owner_id: OWNER_ID.to_owned(),
                    prompt: "a run that hangs".to_owned(),
                },
                WorkflowStartOptions::new(task_queue.as_str(), workflow_id.to_owned()).build(),
            )
            .await
            .expect("start RunWorkflow");
        let result = tokio::time::timeout(
            RESULT_TIMEOUT,
            handle.get_result(WorkflowGetResultOptions::default()),
        )
        .await;
        let elapsed = started.elapsed();
        let json = handle
            .fetch_history(Default::default())
            .to_json()
            .await
            .expect("history");
        stop_worker();
        let result = result
            .unwrap_or_else(|_| {
                panic!(
                    "no result within {RESULT_TIMEOUT:?} ({} attempts of executeInSandbox): \
                     the total time of executeInSandbox is not bounded",
                    calls.execute_attempts.load(Ordering::SeqCst)
                )
            })
            .expect("workflow completes with a result");
        Finished {
            result,
            elapsed,
            history: serde_json::from_slice(&json).expect("history JSON"),
            json,
        }
    };
    let (finished, worker_result) = tokio::join!(body, worker.run());
    worker_result.expect("worker stops cleanly");
    env.shutdown().await.expect("stop the Temporal dev server");
    finished
}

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

fn assert_cleanup_and_report(calls: &Calls, finished: &Finished, state: RunState) {
    assert_eq!(calls.count("deleteSandboxPod"), 1, "one pod delete");
    assert!(
        calls.last_position("executeInSandbox") < calls.position("deleteSandboxPod"),
        "the pod is deleted after the last attempt"
    );
    assert_eq!(calls.count("revokeRunToken"), 1, "one revoke");
    assert!(calls.position("deleteSandboxPod") < calls.position("revokeRunToken"));
    let reports = calls.reports.lock().unwrap();
    assert_eq!(reports.len(), 1, "one final report");
    assert_eq!(reports[0].state, state);
    assert_eq!(reports[0].failure_reason, finished.result.failure_reason);
}

/// T167: every attempt hangs. The bound ends the run `failed`, with cleanup and a report.
#[tokio::test(flavor = "multi_thread")]
async fn a_stuck_run_ends_failed_within_the_bound() {
    let calls = Calls::new(usize::MAX);
    let finished = run_workflow(&calls, "run-bound-stuck").await;

    assert_eq!(
        finished.result.state,
        RunState::Failed,
        "{:?}",
        finished.result
    );
    let attempts = calls.execute_attempts.load(Ordering::SeqCst);
    assert!(
        attempts >= 2,
        "start-to-close timeouts were retried as worker losses: {attempts} attempts"
    );
    assert!(
        finished.elapsed <= TIMEOUTS.schedule_to_close + SLACK,
        "the run ended within the bound: {:?}",
        finished.elapsed
    );
    let reason = finished.result.failure_reason.clone().expect("reason");
    for internal in [
        "executeInSandbox",
        "ScheduleToClose",
        "StartToClose",
        "schedule-to-close",
        "start-to-close",
        "activity",
    ] {
        assert!(
            !reason.contains(internal),
            "the reason shows an internal name ({internal}): {reason}"
        );
    }
    assert!(
        reason.contains("time limit"),
        "the reason names the time limit: {reason}"
    );
    assert_cleanup_and_report(&calls, &finished, RunState::Failed);

    assert!(
        patch_ids(&finished.history)
            .iter()
            .any(|id| id == EXECUTE_TIME_BOUND_PATCH),
        "the history records the patch marker {EXECUTE_TIME_BOUND_PATCH}"
    );
    // Replay compares commands, not timeout values, so the short timeouts replay too.
    if let Ok(dir) = std::env::var(RECORD_DIR_VAR) {
        let path = std::path::Path::new(&dir).join("us4-execute-time-limit-reached.json");
        std::fs::write(path, &finished.json).expect("write the history");
    }
}

/// T167: a healthy run with worker losses (two attempts time out) still completes.
#[tokio::test(flavor = "multi_thread")]
async fn a_run_with_worker_losses_is_not_cut_by_the_bound() {
    let calls = Calls::new(2);
    let finished = run_workflow(&calls, "run-bound-healthy").await;

    assert_eq!(
        finished.result.state,
        RunState::Completed,
        "{:?}",
        finished.result
    );
    assert_eq!(calls.execute_attempts.load(Ordering::SeqCst), 3);
    assert_cleanup_and_report(&calls, &finished, RunState::Completed);
}
