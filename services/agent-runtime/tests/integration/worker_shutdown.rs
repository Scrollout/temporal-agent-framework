//! Worker shutdown test (T154, User Story 4): a worker that stops on SIGTERM ends in a bounded
//! time, and the run goes on at once on another worker.
//!
//! Source: specs/001-tracer-bullet/contracts/internal-contracts.md section 1 (`executeInSandbox`
//! heartbeats `lastSeq`; on retry it reattaches to the same pod `run-<runId>`; on cancel it keeps
//! the pod; worker shutdown), section 2 (ingest), section 4 (runner JSON lines); spec.md User
//! Story 4 (a worker restart loses no output and repeats none); FR-010; Constitution II, VIII.
//!
//! Approach: as in `worker_restart.rs` (T074), with the same fakes
//! (`tests/support/worker_fakes.rs`). The workers use the production options
//! ([`agent_runtime::worker::options`]) with a short shutdown grace period.
//!
//! Steps:
//! 1. Worker 1 (workflow and activities) runs on its own thread and Tokio runtime. Worker 2 runs
//!    on the test runtime from step 3.
//! 2. The runner prints chunks 1–5. Worker 1 forwards them and heartbeats `lastSeq` 5.
//! 3. Worker 2 starts. Worker 1 gets a graceful shutdown, as on SIGTERM. The runner prints
//!    chunks 6–15 while worker 1 still runs its grace period.
//! 4. After the grace period, the SDK cancels the attempt of worker 1 with the reason "worker
//!    shutdown". The activity stops forwarding and keeps the pod. The SDK reports a retryable
//!    failure with the last heartbeat.
//! 5. The server retries `executeInSandbox` at once on worker 2. It reattaches and forwards the
//!    rest. The runner prints chunks 16–25 and `done`.
//!
//! What the test asserts:
//! - Worker 1 stops within the grace period plus a short slack, while the run is still active.
//! - Attempt 2 starts on worker 2 well before the heartbeat timeout (30 s). Its last failure is
//!   the worker shutdown, not a heartbeat timeout.
//! - The pod stays across the shutdown: no pod delete before the retry, one pod create in total.
//! - The ingest fake saw each `seq` from 1 to 25 exactly once, in order.
//! - The run ends `completed`, and the pod is deleted.
//!
//! Second test (T158): [`WORKER_SHUTDOWNS`] worker shutdowns in one run. A worker shutdown is a
//! worker loss; it does not use the budget of `EXECUTE_MAX_ATTEMPTS` sandbox errors. Workers 1 to
//! 3 shut down one after the other while the run streams; worker 4 ends the run. The run ends
//! `completed`, with one pod create and each `seq` forwarded once, in order.
//!
//! Third test (T158): with the real activity, retryable sandbox errors (control-api answers `503`
//! to chunks) still end the run `failed` after `EXECUTE_MAX_ATTEMPTS` attempts, although the
//! server allows more for worker loss. The count travels in the heartbeat details.
//!
//! Setup: `AGENT_RUNTIME_TEST_TEMPORAL` (path of the Temporal CLI, or `download`), as in
//! `run_workflow.rs`. Duration: a few seconds per test.

#[path = "../support/worker_fakes.rs"]
#[allow(dead_code)]
mod worker_fakes;

use std::{
    net::SocketAddr,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use agent_runtime::{
    sandbox::pod::pod_name,
    worker,
    workflows::run::{
        EXECUTE_HEARTBEAT_TIMEOUT, EXECUTE_MAX_ATTEMPTS, RunInput, RunOutcome, RunState,
        RunWorkflow,
    },
};
use temporalio_client::{
    Client, ClientOptions, ConnectionOptions, Url, WorkflowGetResultOptions, WorkflowStartOptions,
};
use temporalio_sdk::{
    Runtime, Worker,
    testing::{LocalWorkflowEnvironmentOptions, WorkflowEnvironment},
};
use worker_fakes::{
    Fake, OWNER_ID, PROMPT, RUN_ID, Shared, activities, execute_started, free_port, serve,
    server_executable, server_heartbeat, text, wait_for,
};

const STOPPING_WORKER_IDENTITY: &str = "agent-runtime-worker-1";

/// Shutdown grace period of both workers in this test. Production: 5 s from the overlays.
const GRACE: Duration = Duration::from_secs(1);

/// Chunks forwarded by worker 1 before its shutdown starts.
const BEFORE_SHUTDOWN: u32 = 5;
/// Chunks the runner prints while worker 1 shuts down.
const DURING_SHUTDOWN: u32 = 15;
/// Last chunk; printed after worker 2 reattached.
const LAST: u32 = 25;

/// Longest wait for a condition in the test body.
const WAIT_LIMIT: Duration = Duration::from_secs(30);
/// Longest time from the shutdown signal to worker 1's end: the grace period plus slack.
const STOP_LIMIT: Duration = Duration::from_secs(6);
/// Longest time from the shutdown signal to the retry on worker 2. Well below the heartbeat
/// timeout: the retry must not wait for it.
const RETRY_LIMIT: Duration = Duration::from_secs(8);

/// Worker 1, on its own thread and single-thread Tokio runtime. A message on `signal` starts a
/// graceful shutdown, as SIGTERM does in `cmd/worker/main.rs`.
struct StoppingWorker {
    signal: tokio::sync::oneshot::Sender<()>,
    thread: std::thread::JoinHandle<Result<(), String>>,
}

impl StoppingWorker {
    fn start(server: Url, task_queue: String, fake_addr: SocketAddr) -> Self {
        Self::start_as(STOPPING_WORKER_IDENTITY, server, task_queue, fake_addr)
    }

    fn start_as(identity: &str, server: Url, task_queue: String, fake_addr: SocketAddr) -> Self {
        let identity = identity.to_owned();
        let (signal, signalled) = tokio::sync::oneshot::channel::<()>();
        let thread = std::thread::spawn(move || {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("worker 1 runtime");
            rt.block_on(async move {
                let connection = ConnectionOptions::new(server).identity(identity).build();
                let client = Client::connect(connection, ClientOptions::new("default").build())
                    .await
                    .expect("worker 1 connects");
                let runtime = Runtime::from_current_tokio(Default::default()).expect("runtime");
                let options = worker::options(&task_queue, activities(fake_addr), GRACE)
                    .expect("worker 1 options");
                let worker = Worker::new(&runtime, client, options).expect("worker 1");
                worker
                    .run_until(async {
                        let _ = signalled.await;
                    })
                    .await
                    .map_err(|e| e.to_string())
            })
        });
        Self { signal, thread }
    }

    /// Starts the graceful shutdown and waits until the worker has stopped.
    async fn shut_down(self) -> Result<(), String> {
        let _ = self.signal.send(());
        wait_for(
            "the worker stops after the grace period",
            STOP_LIMIT,
            || self.thread.is_finished(),
        )
        .await;
        self.thread.join().expect("worker thread")
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_worker_shutdown_hands_the_run_to_another_worker_at_once() {
    let port = free_port();
    let env = WorkflowEnvironment::start_local(
        LocalWorkflowEnvironmentOptions::builder()
            .server_executable(server_executable())
            .port(port)
            .startup_timeout(Duration::from_secs(30))
            .build(),
    )
    .await
    .expect("start the Temporal dev server");
    let client = env.client().clone();
    let server: Url = format!("http://127.0.0.1:{port}").parse().unwrap();
    let task_queue = format!("agent-runtime-shutdown-test-{}", std::process::id());
    let fake: Shared = Arc::new(Mutex::new(Fake::default()));
    let fake_addr = serve(fake.clone()).await;

    // 1. Worker 1 takes the run.
    let worker_1 = StoppingWorker::start(server, task_queue.clone(), fake_addr);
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
    wait_for("worker 1 follows the runner log", WAIT_LIMIT, || {
        fake.lock().unwrap().count("GET log") == 1
    })
    .await;

    // 2. The runner prints chunks 1-5; worker 1 forwards them and heartbeats lastSeq 5.
    fake.lock().unwrap().print_chunks(1..=BEFORE_SHUTDOWN);
    wait_for("worker 1 forwarded chunks 1-5", WAIT_LIMIT, || {
        fake.lock().unwrap().chunks.len() >= BEFORE_SHUTDOWN as usize
    })
    .await;
    let deadline = Instant::now() + WAIT_LIMIT;
    while server_heartbeat(&handle).await != Some(BEFORE_SHUTDOWN) {
        assert!(
            Instant::now() < deadline,
            "the server holds the heartbeat lastSeq {BEFORE_SHUTDOWN}"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }

    // 3. Worker 2 starts; worker 1 shuts down gracefully while the runner goes on.
    let runtime = Runtime::from_current_tokio(Default::default()).expect("runtime");
    let worker_2 = Worker::new(
        &runtime,
        client.clone(),
        worker::options(&task_queue, activities(fake_addr), GRACE).expect("worker 2 options"),
    )
    .expect("worker 2");
    let (stop_worker_2, worker_2_stopped) = tokio::sync::oneshot::channel::<()>();

    let body = async {
        let shutdown_at = Instant::now();
        let _ = worker_1.signal.send(());
        fake.lock()
            .unwrap()
            .print_chunks(BEFORE_SHUTDOWN + 1..=DURING_SHUTDOWN);

        // 4. Worker 1 ends after the grace period, without waiting for the run.
        wait_for("worker 1 stops after the grace period", STOP_LIMIT, || {
            worker_1.thread.is_finished()
        })
        .await;
        let stopped_after = shutdown_at.elapsed();
        let worker_1_result = worker_1.thread.join().expect("worker 1 thread");

        // 5. Worker 2 gets the retry at once and reattaches to the same pod.
        wait_for("worker 2 reattaches", RETRY_LIMIT, || {
            fake.lock().unwrap().count("GET log") == 2
        })
        .await;
        let retried_after = shutdown_at.elapsed();
        let deletes_before_retry = fake
            .lock()
            .unwrap()
            .count(&format!("DELETE pod {}", pod_name(RUN_ID)));
        wait_for("worker 2 forwarded the shutdown output", WAIT_LIMIT, || {
            fake.lock().unwrap().chunks.len() >= DURING_SHUTDOWN as usize
        })
        .await;
        {
            let mut f = fake.lock().unwrap();
            f.print_chunks(DURING_SHUTDOWN + 1..=LAST);
            f.print_done();
        }
        let result: RunOutcome = tokio::time::timeout(
            WAIT_LIMIT,
            handle.get_result(WorkflowGetResultOptions::default()),
        )
        .await
        .expect("workflow result within the time limit")
        .expect("workflow completes with a result");
        let started = execute_started(&handle).await;
        let _ = stop_worker_2.send(());
        (
            result,
            worker_1_result,
            stopped_after,
            retried_after,
            deletes_before_retry,
            started,
        )
    };
    let (
        (
            result,
            worker_1_result,
            stopped_after,
            retried_after,
            deletes_before_retry,
            (attempt, identity, last_failure),
        ),
        worker_2_result,
    ) = tokio::join!(
        body,
        worker_2.run_until(async {
            let _ = worker_2_stopped.await;
        })
    );
    worker_2_result.expect("worker 2 stops cleanly");
    env.shutdown().await.expect("stop the Temporal dev server");
    eprintln!(
        "worker 1 stopped {stopped_after:?} after the signal; attempt 2 reattached \
         {retried_after:?} after the signal (grace {GRACE:?}, heartbeat timeout \
         {EXECUTE_HEARTBEAT_TIMEOUT:?})"
    );

    let f = fake.lock().unwrap();
    assert_eq!(
        result,
        RunOutcome {
            state: RunState::Completed,
            failure_reason: None
        },
        "kube requests: {:?}",
        f.requests
    );

    // Worker 1 stopped in a bounded time, while the run was still active.
    worker_1_result.expect("worker 1 stops cleanly");
    assert!(
        stopped_after >= GRACE && stopped_after < STOP_LIMIT,
        "worker 1 waits the grace period, then stops: {stopped_after:?}"
    );

    // The retry came at once from the shutdown failure, on worker 2.
    assert!(
        retried_after < EXECUTE_HEARTBEAT_TIMEOUT / 3,
        "the retry does not wait for the heartbeat timeout: {retried_after:?}"
    );
    assert_eq!(attempt, 2, "executeInSandbox ran a second attempt");
    assert_ne!(identity, STOPPING_WORKER_IDENTITY, "worker 2 ran the retry");
    let failure = last_failure.to_string();
    assert!(
        failure.contains("WorkerShutdown") && !failure.to_lowercase().contains("heartbeat"),
        "attempt 1 ended by the worker shutdown: {last_failure}"
    );

    // The pod stayed across the shutdown: one create, no delete before the retry.
    assert_eq!(deletes_before_retry, 0, "{:?}", f.requests);
    assert_eq!(
        f.count("POST pods"),
        1,
        "no pod create on retry: {:?}",
        f.requests
    );
    assert_eq!(f.count("GET log"), 2, "{:?}", f.requests);
    assert!(f.pod.is_none(), "no pod remains after the run");

    // No lost chunk, no duplicate, in order.
    let expected: Vec<(u64, String)> = (1..=LAST).map(|s| (u64::from(s), text(s))).collect();
    assert_eq!(f.chunks, expected, "each seq forwarded once, in order");
    let state_reports = f
        .ingest_paths
        .iter()
        .filter(|p| p.ends_with("/state"))
        .count();
    assert_eq!(state_reports, 1, "one reportState");
}

/// Worker shutdowns in one run for the T158 test: more than the sandbox error budget.
const WORKER_SHUTDOWNS: u32 = 3;
/// Chunks the runner prints while each worker holds the run.
const CHUNKS_PER_WORKER: u32 = 5;

/// T158: worker loss does not use the sandbox error budget. [`WORKER_SHUTDOWNS`] workers shut down
/// during one run (as in three rollouts), each after it forwarded its chunks. The run still ends
/// `completed`, on one pod, with each `seq` once.
#[tokio::test(flavor = "multi_thread")]
async fn worker_shutdowns_beyond_the_sandbox_error_budget_do_not_fail_the_run() {
    assert!(WORKER_SHUTDOWNS >= EXECUTE_MAX_ATTEMPTS as u32);
    let port = free_port();
    let env = WorkflowEnvironment::start_local(
        LocalWorkflowEnvironmentOptions::builder()
            .server_executable(server_executable())
            .port(port)
            .startup_timeout(Duration::from_secs(30))
            .build(),
    )
    .await
    .expect("start the Temporal dev server");
    let client = env.client().clone();
    let server: Url = format!("http://127.0.0.1:{port}").parse().unwrap();
    let task_queue = format!("agent-runtime-shutdowns-test-{}", std::process::id());
    let fake: Shared = Arc::new(Mutex::new(Fake::default()));
    let fake_addr = serve(fake.clone()).await;
    let start_worker = |n: u32| {
        StoppingWorker::start_as(
            &format!("agent-runtime-worker-{n}"),
            server.clone(),
            task_queue.clone(),
            fake_addr,
        )
    };

    let mut worker = start_worker(1);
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
    wait_for("worker 1 follows the runner log", WAIT_LIMIT, || {
        fake.lock().unwrap().count("GET log") == 1
    })
    .await;

    for n in 1..=WORKER_SHUTDOWNS {
        // Worker n forwards its chunks, and the server holds their heartbeat.
        let last = n * CHUNKS_PER_WORKER;
        fake.lock()
            .unwrap()
            .print_chunks(last - CHUNKS_PER_WORKER + 1..=last);
        wait_for("the worker forwarded its chunks", WAIT_LIMIT, || {
            fake.lock().unwrap().chunks.len() >= last as usize
        })
        .await;
        let deadline = Instant::now() + WAIT_LIMIT;
        while server_heartbeat(&handle).await != Some(last) {
            assert!(
                Instant::now() < deadline,
                "the server holds the heartbeat lastSeq {last}"
            );
            tokio::time::sleep(Duration::from_millis(50)).await;
        }

        // Worker n+1 starts; worker n shuts down. Worker n+1 must get the retry.
        let next = start_worker(n + 1);
        worker
            .shut_down()
            .await
            .unwrap_or_else(|e| panic!("worker {n} stops cleanly: {e}"));
        worker = next;
        let deadline = Instant::now() + RETRY_LIMIT;
        while fake.lock().unwrap().count("GET log") != (n + 1) as usize {
            if Instant::now() >= deadline {
                let ended = tokio::time::timeout(
                    Duration::from_secs(5),
                    handle.get_result(WorkflowGetResultOptions::default()),
                )
                .await;
                panic!(
                    "worker {} did not reattach after {n} worker shutdowns; the run: {ended:?}",
                    n + 1
                );
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    // The last worker ends the run.
    let last = (WORKER_SHUTDOWNS + 1) * CHUNKS_PER_WORKER;
    {
        let mut f = fake.lock().unwrap();
        f.print_chunks(WORKER_SHUTDOWNS * CHUNKS_PER_WORKER + 1..=last);
        f.print_done();
    }
    let result: RunOutcome = tokio::time::timeout(
        WAIT_LIMIT,
        handle.get_result(WorkflowGetResultOptions::default()),
    )
    .await
    .expect("workflow result within the time limit")
    .expect("workflow completes with a result");
    let (attempt, _, _) = execute_started(&handle).await;
    // Replay history of this case (tests/replay/README.md): `RECORD_HISTORY_DIR` set.
    if let Ok(dir) = std::env::var("RECORD_HISTORY_DIR") {
        let json = handle
            .fetch_history(Default::default())
            .to_json()
            .await
            .expect("history");
        std::fs::write(
            std::path::Path::new(&dir).join("us4-worker-shutdowns.json"),
            json,
        )
        .expect("write the history");
    }
    worker.shut_down().await.expect("the last worker stops");
    env.shutdown().await.expect("stop the Temporal dev server");

    let f = fake.lock().unwrap();
    assert_eq!(
        result,
        RunOutcome {
            state: RunState::Completed,
            failure_reason: None
        },
        "kube requests: {:?}",
        f.requests
    );
    assert_eq!(
        attempt,
        u64::from(WORKER_SHUTDOWNS) + 1,
        "one attempt per worker"
    );
    assert_eq!(f.count("POST pods"), 1, "one pod: {:?}", f.requests);
    assert_eq!(
        f.count(&format!("DELETE pod {}", pod_name(RUN_ID))),
        1,
        "the workflow deletes the pod once, at the end: {:?}",
        f.requests
    );
    assert!(f.pod.is_none(), "no pod remains after the run");
    let expected: Vec<(u64, String)> = (1..=last).map(|s| (u64::from(s), text(s))).collect();
    assert_eq!(f.chunks, expected, "each seq forwarded once, in order");
}

/// T158: the real activity ends the retries after `EXECUTE_MAX_ATTEMPTS` sandbox errors.
#[tokio::test(flavor = "multi_thread")]
async fn sandbox_errors_still_end_the_run_after_the_budget() {
    let port = free_port();
    let env = WorkflowEnvironment::start_local(
        LocalWorkflowEnvironmentOptions::builder()
            .server_executable(server_executable())
            .port(port)
            .startup_timeout(Duration::from_secs(30))
            .build(),
    )
    .await
    .expect("start the Temporal dev server");
    let client = env.client().clone();
    let server: Url = format!("http://127.0.0.1:{port}").parse().unwrap();
    let task_queue = format!("agent-runtime-budget-test-{}", std::process::id());
    let fake: Shared = Arc::new(Mutex::new(Fake {
        chunks_unavailable: true,
        ..Fake::default()
    }));
    let fake_addr = serve(fake.clone()).await;
    let worker = StoppingWorker::start(server, task_queue.clone(), fake_addr);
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
    wait_for("the runner log is followed", WAIT_LIMIT, || {
        fake.lock().unwrap().count("GET log") == 1
    })
    .await;
    {
        let mut f = fake.lock().unwrap();
        f.print_chunks(1..=3);
        f.print_done();
    }
    let result: RunOutcome = tokio::time::timeout(
        WAIT_LIMIT,
        handle.get_result(WorkflowGetResultOptions::default()),
    )
    .await
    .expect("the run ends within the time limit")
    .expect("workflow completes with a result");
    let (attempt, _, _) = execute_started(&handle).await;
    worker.shut_down().await.expect("the worker stops");
    env.shutdown().await.expect("stop the Temporal dev server");

    assert_eq!(result.state, RunState::Failed, "{result:?}");
    let reason = result.failure_reason.unwrap_or_default();
    assert!(reason.contains("HTTP 503"), "readable reason: {reason}");
    assert_eq!(
        attempt, EXECUTE_MAX_ATTEMPTS as u64,
        "sandbox errors end the retries"
    );
    let f = fake.lock().unwrap();
    assert!(f.chunks.is_empty(), "no chunk accepted");
    assert!(f.pod.is_none(), "the workflow deletes the pod");
}
