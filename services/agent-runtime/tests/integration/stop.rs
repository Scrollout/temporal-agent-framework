//! Workflow tests for the `stop` signal of `agent-runtime.RunWorkflow` (T060, User Story 2).
//!
//! Source: specs/001-tracer-bullet/contracts/internal-contracts.md section 1 (signal `stop`: no
//! payload, cancels the sandbox activity, the final state is `stopped`; `executeInSandbox` keeps
//! the pod on cancel and the workflow deletes it through `deleteSandboxPod` (T153);
//! `revokeRunToken` always runs once at the end, also after stop),
//! data-model.md (Run.state `running` → `stopped` by user stop; a stop on a final run changes
//! nothing) and spec.md User Story 2 (output so far stays, no new output after the stop).
//!
//! Approach: as in `run_workflow.rs` (T036). The real `RunWorkflow` runs on a Temporal CLI dev
//! server; the worker registers MOCK activities with the contract names. The mock
//! `executeInSandbox` "forwards" one chunk every `CHUNK_EVERY` and heartbeats its `seq`, until it
//! sees the cancellation. It then stops forwarding and returns `cancelled`, like the real activity
//! (T063). Like the real activity, it keeps its pod on cancel (T153): it cannot tell a stop from
//! another cancel. The mocks share a pod flag: `executeInSandbox` creates the pod,
//! `deleteSandboxPod` removes it. The real activity's cancellation is tested in
//! `execute_in_sandbox.rs`.
//!
//! "No chunk accepted afterwards": every forwarded chunk is in the call log before the activity
//! saw the cancellation, and the activity saw it before the workflow reported `stopped`. So no
//! chunk can reach control-api after the final state.
//!
//! Setup: `AGENT_RUNTIME_TEST_TEMPORAL` (path of the Temporal CLI, or `download`), as in
//! `run_workflow.rs`. `RECORD_HISTORY_DIR` records the histories for the replay test (T037);
//! see `tests/replay/README.md`.

// The `#[activities]` macro makes one associated constant per activity; the worker uses the
// activities by name only, so the constants look unused.
#![allow(dead_code)]

use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

use agent_runtime::{
    activities::{
        ExecuteInSandboxInput, HEARTBEAT_THROTTLE_INTERVAL, IssuedToken, ReportStateInput,
    },
    workflows::run::{RunInput, RunOutcome, RunState, RunWorkflow},
};
use temporalio_client::{
    WorkflowGetResultOptions, WorkflowQueryOptions, WorkflowSignalOptions, WorkflowStartOptions,
};
use temporalio_macros::activities;
use temporalio_sdk::{
    Runtime, Worker, WorkerOptions,
    activities::{ActivityContext, ActivityError},
    testing::{
        EphemeralExe, EphemeralExeVersion, LocalWorkflowEnvironmentOptions, WorkflowEnvironment,
    },
};

const RECORD_DIR_VAR: &str = "RECORD_HISTORY_DIR";
const ENV_VAR: &str = "AGENT_RUNTIME_TEST_TEMPORAL";
const RUN_ID: &str = "run-test-stop";
const OWNER_ID: &str = "owner-test-1";
const PROMPT: &str = "write a long answer";
const SECRET_NAME: &str = "run-token-run-test-stop";
const RESULT_TIMEOUT: Duration = Duration::from_secs(60);
/// The mock runner prints one chunk this often.
const CHUNK_EVERY: Duration = Duration::from_millis(50);
/// Chunks forwarded before the test sends `stop`.
const CHUNKS_BEFORE_STOP: usize = 3;
/// Longest wait for a condition in the test body.
const WAIT_LIMIT: Duration = Duration::from_secs(30);
/// Stop latency budget in this test: the cancellation reaches the activity at the next heartbeat
/// (sent at most every `HEARTBEAT_THROTTLE_INTERVAL`), then the workflow deletes, revokes, and
/// reports. Generous for a loaded CI host.
const STOP_LATENCY_LIMIT: Duration = Duration::from_secs(10);

/// What the test does, and how the mocks behave.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Case {
    /// `stop` while the runner streams.
    WhileStreaming,
    /// `stop` while `issueRunToken` runs: no sandbox starts.
    BeforeSandbox,
    /// `stop` after the run completed, while the workflow revokes the token.
    AfterCompletion,
    /// As `AfterCompletion`, but control-api stored the stop first: the `reportState` answer
    /// carries the stored final state `stopped` (T125).
    AfterCompletionStoredStopped,
    /// `stop` and the end of `executeInSandbox` reach the workflow in one workflow task (T124):
    /// control-api stored `stopped`, the next chunk batch got `409`, and the activity ended
    /// (`ExecuteEnd::RunEnded` → success) before the cancel reached it.
    StopAndRunEndedInOneTask,
}

impl Case {
    fn stops_after_completion(self) -> bool {
        matches!(
            self,
            Self::AfterCompletion | Self::AfterCompletionStoredStopped
        )
    }
}

/// Behaviour and counters of the mock activities, shared with the test body.
struct Calls {
    case: Case,
    /// Ordered log, e.g. `issueRunToken`, `chunk`, `executeInSandbox:cancelled`.
    log: Mutex<Vec<String>>,
    chunks: AtomicUsize,
    /// Set by the test once the `stop` signal is sent.
    stop_sent: AtomicBool,
    /// `StopAndRunEndedInOneTask`: set by the test to let `executeInSandbox` end.
    release_execute: AtomicBool,
    reports: Mutex<Vec<ReportStateInput>>,
    revoked_run_ids: Mutex<Vec<String>>,
    deleted_run_ids: Mutex<Vec<String>>,
    /// The pod `run-<runId>`: created by `executeInSandbox`, removed by `deleteSandboxPod`.
    pod_exists: AtomicBool,
}

impl Calls {
    fn new(case: Case) -> Arc<Self> {
        Arc::new(Self {
            case,
            log: Mutex::new(Vec::new()),
            chunks: AtomicUsize::new(0),
            stop_sent: AtomicBool::new(false),
            release_execute: AtomicBool::new(false),
            reports: Mutex::new(Vec::new()),
            revoked_run_ids: Mutex::new(Vec::new()),
            deleted_run_ids: Mutex::new(Vec::new()),
            pod_exists: AtomicBool::new(false),
        })
    }

    fn record(&self, name: &str) {
        self.log.lock().unwrap().push(name.to_owned());
    }

    fn log(&self) -> Vec<String> {
        self.log.lock().unwrap().clone()
    }

    fn count(&self, name: &str) -> usize {
        self.log().iter().filter(|n| *n == name).count()
    }

    fn position(&self, name: &str) -> Option<usize> {
        self.log().iter().position(|n| n == name)
    }

    fn last_position(&self, name: &str) -> Option<usize> {
        self.log().iter().rposition(|n| n == name)
    }

    /// Waits until the mocks' state satisfies `ready`.
    async fn wait_for(&self, what: &str, ready: impl Fn(&Self) -> bool) {
        let deadline = Instant::now() + WAIT_LIMIT;
        while !ready(self) {
            assert!(Instant::now() < deadline, "timed out waiting for: {what}");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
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
        run_id: String,
    ) -> Result<IssuedToken, ActivityError> {
        assert_eq!(run_id, RUN_ID);
        self.calls.record("issueRunToken");
        if self.calls.case == Case::BeforeSandbox {
            // The stop arrives while the token is issued.
            self.calls
                .wait_for("stop sent", |c| c.stop_sent.load(Ordering::SeqCst))
                .await;
            // Give the signal time to reach the workflow before this activity completes.
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
        Ok(IssuedToken {
            secret_name: SECRET_NAME.to_owned(),
        })
    }

    /// Streams chunks until cancelled; on cancel stops forwarding and keeps the pod (T063, T153).
    #[activity(name = "executeInSandbox")]
    async fn execute_in_sandbox(
        self: Arc<Self>,
        ctx: ActivityContext,
        input: ExecuteInSandboxInput,
    ) -> Result<(), ActivityError> {
        assert_eq!(input.run_id, RUN_ID);
        self.calls.record("executeInSandbox");
        self.calls.pod_exists.store(true, Ordering::SeqCst);
        if self.calls.case == Case::StopAndRunEndedInOneTask {
            self.calls.record("chunk");
            self.calls.chunks.fetch_add(1, Ordering::SeqCst);
            self.calls
                .wait_for("executeInSandbox released", |c| {
                    c.release_execute.load(Ordering::SeqCst)
                })
                .await;
            // The next batch got `409`: the real activity returns success (T124).
            self.calls.record("executeInSandbox:run-ended");
            return Ok(());
        }
        if self.calls.case.stops_after_completion() {
            for _ in 0..CHUNKS_BEFORE_STOP {
                self.calls.record("chunk");
                self.calls.chunks.fetch_add(1, Ordering::SeqCst);
            }
            return Ok(());
        }
        let mut seq: u32 = 0;
        loop {
            tokio::select! {
                biased;
                _ = ctx.cancelled() => {
                    self.calls.record("executeInSandbox:cancelled");
                    return Err(ActivityError::cancelled());
                }
                _ = tokio::time::sleep(CHUNK_EVERY) => {
                    seq += 1;
                    self.calls.record("chunk");
                    self.calls.chunks.fetch_add(1, Ordering::SeqCst);
                    let _ = ctx.record_heartbeat(seq).await;
                }
            }
        }
    }

    #[activity(name = "deleteSandboxPod")]
    async fn delete_sandbox_pod(
        self: Arc<Self>,
        _ctx: ActivityContext,
        run_id: String,
    ) -> Result<(), ActivityError> {
        self.calls.record("deleteSandboxPod");
        if self.calls.pod_exists.swap(false, Ordering::SeqCst) {
            self.calls.record("deleteSandboxPod:pod-deleted");
        }
        self.calls.deleted_run_ids.lock().unwrap().push(run_id);
        Ok(())
    }

    #[activity(name = "revokeRunToken")]
    async fn revoke_run_token(
        self: Arc<Self>,
        _ctx: ActivityContext,
        run_id: String,
    ) -> Result<(), ActivityError> {
        self.calls.record("revokeRunToken");
        self.calls.revoked_run_ids.lock().unwrap().push(run_id);
        if self.calls.case.stops_after_completion() {
            // The stop arrives now, after the run completed.
            self.calls
                .wait_for("stop sent", |c| c.stop_sent.load(Ordering::SeqCst))
                .await;
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
        Ok(())
    }

    #[activity(name = "reportState")]
    async fn report_state(
        self: Arc<Self>,
        _ctx: ActivityContext,
        input: ReportStateInput,
    ) -> Result<Option<RunOutcome>, ActivityError> {
        self.calls.record("reportState");
        self.calls.reports.lock().unwrap().push(input);
        // The ingest answer: the final state that control-api holds (T125). `None`: an answer
        // without it (`204` of an older control-api).
        Ok(match self.calls.case {
            Case::AfterCompletionStoredStopped => Some(RunOutcome {
                state: RunState::Stopped,
                failure_reason: None,
            }),
            _ => None,
        })
    }
}

struct Finished {
    result: RunOutcome,
    queried: RunOutcome,
    /// Time from the `stop` signal to the workflow result.
    stop_latency: Duration,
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

/// Starts a dev server and a worker, starts `RunWorkflow`, sends `stop` when the case says so,
/// and returns the result.
async fn run_and_stop(calls: &Arc<Calls>, history_name: &str) -> Finished {
    let env = WorkflowEnvironment::start_local(
        LocalWorkflowEnvironmentOptions::builder()
            .server_executable(server_executable())
            .startup_timeout(Duration::from_secs(30))
            .build(),
    )
    .await
    .expect("start the Temporal dev server");
    let client = env.client().clone();
    let task_queue = format!("agent-runtime-stop-test-{}", std::process::id());

    let runtime = Runtime::from_current_tokio(Default::default()).expect("runtime");
    let options = WorkerOptions::new(task_queue.as_str())
        .register_workflow::<RunWorkflow>()
        .expect("register RunWorkflow")
        .register_activities(MockActivities {
            calls: calls.clone(),
        })
        // Same setting as the production worker: cancellation reaches the activity at the next
        // heartbeat sent to the server.
        .max_heartbeat_throttle_interval(HEARTBEAT_THROTTLE_INTERVAL)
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

        match calls.case {
            Case::WhileStreaming => {
                calls
                    .wait_for("chunks forwarded", |c| {
                        c.chunks.load(Ordering::SeqCst) >= CHUNKS_BEFORE_STOP
                    })
                    .await
            }
            Case::BeforeSandbox => {
                calls
                    .wait_for("issueRunToken started", |c| c.count("issueRunToken") > 0)
                    .await
            }
            Case::AfterCompletion | Case::AfterCompletionStoredStopped => {
                calls
                    .wait_for("revokeRunToken started", |c| c.count("revokeRunToken") > 0)
                    .await
            }
            Case::StopAndRunEndedInOneTask => unreachable!("see run_stop_in_one_task"),
        }
        let stopped_at = Instant::now();
        handle
            .signal(RunWorkflow::stop, (), WorkflowSignalOptions::default())
            .await
            .expect("send stop");
        calls.stop_sent.store(true, Ordering::SeqCst);

        let result = tokio::time::timeout(
            RESULT_TIMEOUT,
            handle.get_result(WorkflowGetResultOptions::default()),
        )
        .await
        .expect("workflow result within the time limit")
        .expect("workflow completes with a result");
        let stop_latency = stopped_at.elapsed();
        let queried = handle
            .query(RunWorkflow::state, (), WorkflowQueryOptions::default())
            .await
            .expect("query state");
        if let Ok(dir) = std::env::var(RECORD_DIR_VAR) {
            let json = handle
                .fetch_history(Default::default())
                .to_json()
                .await
                .expect("fetch the workflow history as JSON");
            std::fs::write(
                std::path::Path::new(&dir).join(format!("{history_name}.json")),
                json,
            )
            .expect("write the history file");
        }
        stop_worker();
        Finished {
            result,
            queried,
            stop_latency,
        }
    };
    let (finished, worker_result) = tokio::join!(body, worker.run());
    worker_result.expect("worker stops cleanly");
    env.shutdown().await.expect("stop the Temporal dev server");
    finished
}

fn assert_before(calls: &Calls, first: &str, second: &str) {
    let a = calls
        .position(first)
        .unwrap_or_else(|| panic!("{first} was not called: {:?}", calls.log()));
    let b = calls
        .position(second)
        .unwrap_or_else(|| panic!("{second} was not called: {:?}", calls.log()));
    assert!(a < b, "{first} must run before {second}: {:?}", calls.log());
}

/// Result, query and the single `reportState` agree on `state`.
fn assert_final(calls: &Calls, finished: &Finished, state: RunState) {
    assert_eq!(finished.result.state, state, "{:?}", calls.log());
    assert_eq!(finished.result.failure_reason, None, "no failure reason");
    assert_eq!(
        finished.queried, finished.result,
        "query `state` equals the result"
    );
    let reports = calls.reports.lock().unwrap().clone();
    assert_eq!(reports.len(), 1, "one reportState call");
    assert_eq!(reports[0].run_id, RUN_ID);
    assert_eq!(reports[0].owner_id, OWNER_ID);
    assert_eq!(reports[0].state, state);
    assert_eq!(reports[0].failure_reason, None);
}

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

#[tokio::test(flavor = "multi_thread")]
async fn stop_cancels_the_sandbox_and_ends_stopped() {
    let calls = Calls::new(Case::WhileStreaming);
    let finished = run_and_stop(&calls, "us2-stop-while-streaming").await;

    assert_final(&calls, &finished, RunState::Stopped);
    assert!(
        finished.stop_latency < STOP_LATENCY_LIMIT,
        "stop took {:?}",
        finished.stop_latency
    );
    assert_eq!(
        calls.count("executeInSandbox"),
        1,
        "a cancel is not retried"
    );
    // The activity saw the cancellation (T063) ...
    assert_eq!(
        calls.count("executeInSandbox:cancelled"),
        1,
        "{:?}",
        calls.log()
    );
    // ... and forwarded nothing afterwards: no chunk after the cancellation.
    let cancelled = calls.position("executeInSandbox:cancelled").unwrap();
    let last_chunk = calls
        .last_position("chunk")
        .expect("chunks before the stop");
    assert!(
        last_chunk < cancelled,
        "no chunk after the cancellation: {:?}",
        calls.log()
    );
    // Output so far stays: the chunks before the stop were forwarded.
    assert!(calls.chunks.load(Ordering::SeqCst) >= CHUNKS_BEFORE_STOP);
    // The workflow waits for the cancelled activity, then cleans up and reports.
    assert_before(&calls, "executeInSandbox:cancelled", "deleteSandboxPod");
    assert_eq!(calls.count("deleteSandboxPod"), 1);
    assert_eq!(
        *calls.deleted_run_ids.lock().unwrap(),
        vec![RUN_ID.to_owned()]
    );
    assert_before(&calls, "deleteSandboxPod", "revokeRunToken");
    // T153: the activity keeps the pod on cancel; the workflow's `deleteSandboxPod` removes it.
    assert_eq!(
        calls.count("deleteSandboxPod:pod-deleted"),
        1,
        "deleteSandboxPod found the pod and deleted it: {:?}",
        calls.log()
    );
    assert!(
        !calls.pod_exists.load(Ordering::SeqCst),
        "no pod after the stop"
    );
    assert_before(&calls, "revokeRunToken", "reportState");
    assert_revoked_once(&calls);
    let chunks_at_report = calls.chunks.load(Ordering::SeqCst);
    tokio::time::sleep(CHUNK_EVERY * 4).await;
    assert_eq!(
        calls.chunks.load(Ordering::SeqCst),
        chunks_at_report,
        "no chunk after the final state"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn stop_before_the_sandbox_starts_skips_it() {
    let calls = Calls::new(Case::BeforeSandbox);
    let finished = run_and_stop(&calls, "us2-stop-before-sandbox").await;

    assert_final(&calls, &finished, RunState::Stopped);
    assert_eq!(
        calls.count("executeInSandbox"),
        0,
        "no sandbox after a stop"
    );
    assert_eq!(calls.count("chunk"), 0);
    assert_eq!(calls.count("deleteSandboxPod"), 0, "no pod to delete");
    assert_before(&calls, "issueRunToken", "revokeRunToken");
    assert_before(&calls, "revokeRunToken", "reportState");
    assert_revoked_once(&calls);
}

#[tokio::test(flavor = "multi_thread")]
async fn stop_after_the_run_completed_changes_nothing() {
    let calls = Calls::new(Case::AfterCompletion);
    let finished = run_and_stop(&calls, "us2-stop-after-completion").await;

    assert_final(&calls, &finished, RunState::Completed);
    assert_eq!(calls.count("executeInSandbox"), 1);
    assert_eq!(calls.count("deleteSandboxPod"), 1);
    assert_revoked_once(&calls);
}

/// T125: the stop reached control-api after `executeInSandbox` ended, but before `reportState`.
/// control-api stored `stopped` and answers the `completed` report with it. Result and query
/// follow control-api.
#[tokio::test(flavor = "multi_thread")]
async fn a_stop_stored_after_the_run_completed_ends_stopped() {
    let calls = Calls::new(Case::AfterCompletionStoredStopped);
    let finished = run_and_stop(&calls, "us2-stop-stored-after-completion").await;

    let reports = calls.reports.lock().unwrap().clone();
    assert_eq!(reports.len(), 1, "one reportState call");
    assert_eq!(
        reports[0].state,
        RunState::Completed,
        "the workflow reports what it saw"
    );
    let stopped = RunOutcome {
        state: RunState::Stopped,
        failure_reason: None,
    };
    assert_eq!(finished.result, stopped, "the result is the stored state");
    assert_eq!(finished.queried, stopped, "the query is the stored state");
    assert_eq!(calls.count("deleteSandboxPod"), 1);
    assert_revoked_once(&calls);
}

/// Event types of the Temporal history JSON (`event_type`).
const WORKFLOW_TASK_STARTED: u64 = 6;
const ACTIVITY_TASK_COMPLETED: u64 = 12;
const WORKFLOW_EXECUTION_SIGNALED: u64 = 26;

/// `(event_id, event_type)` of each event of the workflow history.
fn history_events(handle_json: Vec<u8>) -> Vec<(u64, u64)> {
    let value: serde_json::Value = serde_json::from_slice(&handle_json).expect("history JSON");
    value["events"]
        .as_array()
        .expect("events")
        .iter()
        .map(|e| {
            (
                e["event_id"].as_u64().expect("event_id"),
                e["event_type"].as_u64().expect("event_type"),
            )
        })
        .collect()
}

fn workflow_worker(runtime: &Runtime, client: &temporalio_client::Client, queue: &str) -> Worker {
    let options = WorkerOptions::new(queue)
        .register_workflow::<RunWorkflow>()
        .expect("register RunWorkflow")
        // No cache, no sticky queue: the next workflow task goes to any workflow worker.
        .max_cached_workflows(0_usize)
        .build();
    Worker::new(runtime, client.clone(), options).expect("workflow worker")
}

/// T124 case: the `stop` signal and the end of `executeInSandbox` land in ONE workflow task.
/// To make that certain, the workflow worker stops while `executeInSandbox` runs; the signal and
/// the activity result then wait in history until a second workflow worker starts.
async fn run_stop_in_one_task(calls: &Arc<Calls>, history_name: &str) -> Finished {
    let env = WorkflowEnvironment::start_local(
        LocalWorkflowEnvironmentOptions::builder()
            .server_executable(server_executable())
            .startup_timeout(Duration::from_secs(30))
            .build(),
    )
    .await
    .expect("start the Temporal dev server");
    let client = env.client().clone();
    let task_queue = format!("agent-runtime-stop-one-task-{}", std::process::id());

    let runtime = Runtime::from_current_tokio(Default::default()).expect("runtime");
    let activity_options = WorkerOptions::new(task_queue.as_str())
        .register_activities(MockActivities {
            calls: calls.clone(),
        })
        .max_heartbeat_throttle_interval(HEARTBEAT_THROTTLE_INTERVAL)
        .build();
    let mut activity_worker =
        Worker::new(&runtime, client.clone(), activity_options).expect("activity worker");
    let stop_activity_worker = activity_worker.shutdown_handle();
    let mut first = workflow_worker(&runtime, &client, &task_queue);
    let stop_first = first.shutdown_handle();
    let (first_done, first_stopped) = tokio::sync::oneshot::channel::<()>();
    let first_run = async {
        let result = first.run().await;
        let _ = first_done.send(());
        result
    };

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
        calls
            .wait_for("executeInSandbox started", |c| {
                c.count("executeInSandbox") > 0
            })
            .await;
        // No workflow worker from now on: new events wait for the next workflow task.
        stop_first();
        first_stopped.await.expect("first workflow worker stopped");

        let stopped_at = Instant::now();
        handle
            .signal(RunWorkflow::stop, (), WorkflowSignalOptions::default())
            .await
            .expect("send stop");
        calls.stop_sent.store(true, Ordering::SeqCst);
        calls.release_execute.store(true, Ordering::SeqCst);
        // Wait until history holds both the signal and the activity result.
        let deadline = Instant::now() + WAIT_LIMIT;
        let events = loop {
            let json = handle
                .fetch_history(Default::default())
                .to_json()
                .await
                .expect("history");
            let events = history_events(json);
            let count = |t| events.iter().filter(|(_, et)| *et == t).count();
            // The first completed activity is `issueRunToken`; the second `executeInSandbox`.
            if count(ACTIVITY_TASK_COMPLETED) >= 2 && count(WORKFLOW_EXECUTION_SIGNALED) == 1 {
                break events;
            }
            assert!(
                Instant::now() < deadline,
                "signal and activity result in history"
            );
            tokio::time::sleep(Duration::from_millis(50)).await;
        };
        let id_of = |t| {
            events
                .iter()
                .filter(|(_, et)| *et == t)
                .map(|(id, _)| *id)
                .max()
                .unwrap()
        };
        let last_task_started = events
            .iter()
            .filter(|(_, et)| *et == WORKFLOW_TASK_STARTED)
            .map(|(id, _)| *id)
            .max()
            .unwrap();
        assert!(
            last_task_started < id_of(ACTIVITY_TASK_COMPLETED)
                && last_task_started < id_of(WORKFLOW_EXECUTION_SIGNALED),
            "both events wait for the same workflow task: {events:?}"
        );

        let mut second = workflow_worker(&runtime, &client, &task_queue);
        let stop_second = second.shutdown_handle();
        let outcome = async {
            let result = tokio::time::timeout(
                RESULT_TIMEOUT,
                handle.get_result(WorkflowGetResultOptions::default()),
            )
            .await
            .expect("workflow result within the time limit")
            .expect("workflow completes with a result");
            let stop_latency = stopped_at.elapsed();
            let queried = handle
                .query(RunWorkflow::state, (), WorkflowQueryOptions::default())
                .await
                .expect("query state");
            if let Ok(dir) = std::env::var(RECORD_DIR_VAR) {
                let json = handle
                    .fetch_history(Default::default())
                    .to_json()
                    .await
                    .expect("fetch the workflow history as JSON");
                std::fs::write(
                    std::path::Path::new(&dir).join(format!("{history_name}.json")),
                    json,
                )
                .expect("write the history file");
            }
            stop_second();
            stop_activity_worker();
            Finished {
                result,
                queried,
                stop_latency,
            }
        };
        let (finished, second_result) = tokio::join!(outcome, second.run());
        second_result.expect("second workflow worker stops cleanly");
        finished
    };
    let (finished, first_result, activity_result) =
        tokio::join!(body, first_run, activity_worker.run());
    first_result.expect("first workflow worker stops cleanly");
    activity_result.expect("activity worker stops cleanly");
    env.shutdown().await.expect("stop the Temporal dev server");
    finished
}

/// T124: a stop and a `409`-ended `executeInSandbox` in one workflow task give `stopped`, never
/// `completed` or `failed`.
#[tokio::test(flavor = "multi_thread")]
async fn stop_and_run_ended_in_one_task_end_stopped() {
    let calls = Calls::new(Case::StopAndRunEndedInOneTask);
    let finished = run_stop_in_one_task(&calls, "us2-stop-and-run-ended-in-one-task").await;

    assert_eq!(
        calls.count("executeInSandbox:run-ended"),
        1,
        "{:?}",
        calls.log()
    );
    let reports = calls.reports.lock().unwrap().clone();
    assert_eq!(reports.len(), 1, "one reportState call");
    assert_eq!(
        reports[0].state,
        RunState::Stopped,
        "the workflow itself reports stopped"
    );
    assert_final(&calls, &finished, RunState::Stopped);
    assert_eq!(calls.count("deleteSandboxPod"), 1);
    assert_before(&calls, "deleteSandboxPod", "revokeRunToken");
    assert_before(&calls, "revokeRunToken", "reportState");
    assert_revoked_once(&calls);
}
