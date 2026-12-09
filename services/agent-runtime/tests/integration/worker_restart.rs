//! Worker restart test (T074, User Story 4): a run survives the loss of the agent-runtime worker.
//!
//! Source: specs/001-tracer-bullet/contracts/internal-contracts.md section 1 (`executeInSandbox`
//! heartbeats `lastSeq`; on retry it reattaches to the same pod `run-<runId>`; heartbeat timeout
//! 30 s), section 2 (ingest: duplicate `seq` values are ignored), section 4 (runner JSON lines);
//! spec.md User Story 4 (a worker restart loses no output and repeats none); research.md R5.
//!
//! Approach: the real `RunWorkflow` and the real `RunActivities` run on a Temporal CLI dev
//! server. Fakes on one ephemeral port (`tests/support/worker_fakes.rs`) play the Kubernetes API
//! (Secrets and pods; a real `kube::Client` points at it), the broker token API, and the
//! control-api ingest API.
//!
//! The fake pod holds the runner output as a printed log, as Kubernetes does: each log request
//! returns every line printed so far, then follows new lines until the runner exits. The test
//! "prints" the runner lines.
//!
//! Steps:
//! 1. Worker 1 (workflow and activities) runs on its own single-thread Tokio runtime.
//! 2. The runner prints chunks 1–5. Worker 1 forwards them and heartbeats `lastSeq` 5.
//! 3. Once the server holds the heartbeat details 5, worker 1 dies: its runtime stops polling
//!    and is shut down, so its tasks are dropped. No completion, no further heartbeat, no
//!    graceful shutdown: as a killed process.
//! 4. While no worker runs, the runner prints chunks 6–15.
//! 5. Worker 2 starts. After the heartbeat timeout (30 s, the contract value; there is no
//!    shorter setting) the server retries `executeInSandbox` on worker 2.
//! 6. Once worker 2 follows the log, the runner prints chunks 16–25 and `done`.
//!
//! What the test asserts, and why:
//! - The retry read `lastSeq` 5 from the heartbeat details: it reattached to the pod with a read
//!   only. There is one pod create in total (a retry with `lastSeq` 0 would create again and get
//!   `409`).
//! - The ingest fake saw each `seq` from 1 to 25 exactly once, in order. Exact, because the test
//!   kills worker 1 only after the server holds the heartbeat of the last forwarded `seq`.
//!   If a worker dies between a forwarded batch and its heartbeat (heartbeats are sent at most
//!   every `HEARTBEAT_THROTTLE_INTERVAL`), the retry sends those chunks again. control-api ignores
//!   duplicate `seq` values (contract section 2), so users still see each chunk once.
//! - The history shows attempt 2 of `executeInSandbox`, after a heartbeat timeout.
//! - The run ends `completed`, and the pod is deleted.
//!
//! Setup: `AGENT_RUNTIME_TEST_TEMPORAL` (path of the Temporal CLI, or `download`), as in
//! `run_workflow.rs`. Duration: about 35 s (the heartbeat timeout).

#[path = "../support/worker_fakes.rs"]
#[allow(dead_code)]
mod worker_fakes;

use std::{
    net::SocketAddr,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use agent_runtime::{
    config::DEFAULT_SHUTDOWN_GRACE,
    sandbox::pod::pod_name,
    workflows::run::{EXECUTE_HEARTBEAT_TIMEOUT, RunInput, RunOutcome, RunState, RunWorkflow},
};
use temporalio_client::{
    Client, ClientOptions, ConnectionOptions, Url, WorkflowGetResultOptions, WorkflowStartOptions,
};
use temporalio_sdk::{
    Runtime, Worker, WorkerOptions,
    testing::{LocalWorkflowEnvironmentOptions, WorkflowEnvironment},
};
use worker_fakes::{
    Fake, OWNER_ID, PROMPT, RUN_ID, Shared, activities, execute_started, free_port, serve,
    server_executable, server_heartbeat, text, wait_for,
};

const DEAD_WORKER_IDENTITY: &str = "agent-runtime-worker-1";

/// Chunks forwarded by worker 1 before it dies.
const BEFORE_KILL: u32 = 5;
/// Chunks the runner prints while no worker runs.
const DURING_OUTAGE: u32 = 15;
/// Last chunk; printed after worker 2 reattached.
const LAST: u32 = 25;

/// Longest wait for a condition before the heartbeat timeout matters.
const WAIT_LIMIT: Duration = Duration::from_secs(30);
/// Longest wait for the retry: heartbeat timeout plus slack for the server timer and retry delay.
const RETRY_LIMIT: Duration = Duration::from_secs(60);

// ---------- workers ----------

/// The production worker options (`agent_runtime::worker::options`, used by
/// `cmd/worker/main.rs`).
fn worker_options(task_queue: &str, fake_addr: SocketAddr) -> WorkerOptions {
    agent_runtime::worker::options(task_queue, activities(fake_addr), DEFAULT_SHUTDOWN_GRACE)
        .expect("worker options")
}

/// Worker 1, on its own thread and single-thread Tokio runtime. `kill` ends it like a killed
/// process: the runtime stops at once and its tasks are dropped. No completion, no heartbeat,
/// no graceful shutdown reaches the server.
struct DoomedWorker {
    kill: tokio::sync::oneshot::Sender<()>,
    thread: std::thread::JoinHandle<()>,
}

impl DoomedWorker {
    fn start(server: Url, task_queue: String, fake_addr: SocketAddr) -> Self {
        let (kill, killed) = tokio::sync::oneshot::channel::<()>();
        let thread = std::thread::spawn(move || {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("worker 1 runtime");
            rt.block_on(async move {
                let connection = ConnectionOptions::new(server)
                    .identity(DEAD_WORKER_IDENTITY.to_owned())
                    .build();
                let client = Client::connect(connection, ClientOptions::new("default").build())
                    .await
                    .expect("worker 1 connects");
                let runtime = Runtime::from_current_tokio(Default::default()).expect("runtime");
                let mut worker =
                    Worker::new(&runtime, client, worker_options(&task_queue, fake_addr))
                        .expect("worker 1");
                tokio::select! {
                    result = worker.run() => panic!("worker 1 ended before the kill: {result:?}"),
                    _ = killed => {}
                }
                // A killed process runs no destructors.
                std::mem::forget(worker);
                std::mem::forget(runtime);
            });
            // Drops every task of worker 1 (activity, heartbeats, polls) without running them.
            rt.shutdown_background();
        });
        Self { kill, thread }
    }

    fn kill(self) {
        let _ = self.kill.send(());
        self.thread.join().expect("worker 1 thread");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_worker_restart_reattaches_from_the_heartbeat_and_loses_no_chunk() {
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
    let task_queue = format!("agent-runtime-restart-test-{}", std::process::id());
    let fake: Shared = Arc::new(Mutex::new(Fake::default()));
    let fake_addr = serve(fake.clone()).await;

    // 1. Worker 1 takes the run.
    let worker_1 = DoomedWorker::start(server, task_queue.clone(), fake_addr);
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
    fake.lock().unwrap().print_chunks(1..=BEFORE_KILL);
    wait_for("worker 1 forwarded chunks 1-5", WAIT_LIMIT, || {
        fake.lock().unwrap().chunks.len() >= BEFORE_KILL as usize
    })
    .await;
    let deadline = Instant::now() + WAIT_LIMIT;
    while server_heartbeat(&handle).await != Some(BEFORE_KILL) {
        assert!(
            Instant::now() < deadline,
            "the server holds the heartbeat lastSeq {BEFORE_KILL}"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }

    // 3. Worker 1 dies.
    worker_1.kill();
    let killed_at = Instant::now();

    // 4. The runner goes on while no worker runs.
    fake.lock()
        .unwrap()
        .print_chunks(BEFORE_KILL + 1..=DURING_OUTAGE);
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(
        fake.lock().unwrap().chunks.len(),
        BEFORE_KILL as usize,
        "a dead worker forwards nothing"
    );

    // 5. Worker 2 starts and gets the retry after the heartbeat timeout.
    let runtime = Runtime::from_current_tokio(Default::default()).expect("runtime");
    let mut worker_2 = Worker::new(
        &runtime,
        client.clone(),
        worker_options(&task_queue, fake_addr),
    )
    .expect("worker 2");
    let stop_worker_2 = worker_2.shutdown_handle();

    let body = async {
        wait_for("worker 2 reattaches", RETRY_LIMIT, || {
            fake.lock().unwrap().count("GET log") == 2
        })
        .await;
        let retried_after = killed_at.elapsed();
        wait_for("worker 2 forwarded the outage output", WAIT_LIMIT, || {
            fake.lock().unwrap().chunks.len() >= DURING_OUTAGE as usize
        })
        .await;

        // 6. More output after the reattach, then done.
        {
            let mut f = fake.lock().unwrap();
            f.print_chunks(DURING_OUTAGE + 1..=LAST);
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
        stop_worker_2();
        (result, retried_after, started)
    };
    let ((result, retried_after, (attempt, identity, last_failure)), worker_result) =
        tokio::join!(body, worker_2.run());
    worker_result.expect("worker 2 stops cleanly");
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

    // The retry came from the heartbeat timeout, on worker 2.
    assert!(
        retried_after >= EXECUTE_HEARTBEAT_TIMEOUT - Duration::from_secs(2),
        "the retry waits for the heartbeat timeout: {retried_after:?}"
    );
    assert_eq!(attempt, 2, "executeInSandbox ran a second attempt");
    assert_ne!(identity, DEAD_WORKER_IDENTITY, "worker 2 ran the retry");
    let failure = last_failure.to_string().to_lowercase();
    assert!(
        failure.contains("heartbeat"),
        "attempt 1 ended by the heartbeat timeout: {last_failure}"
    );

    // The retry read lastSeq 5 and reattached: one pod create in total, one follow per attempt.
    assert_eq!(
        f.count("POST pods"),
        1,
        "no pod create on retry: {:?}",
        f.requests
    );
    assert_eq!(f.count("GET log"), 2, "{:?}", f.requests);
    assert_eq!(
        f.requests
            .iter()
            .filter(|r| *r == &format!("DELETE pod {}", pod_name(RUN_ID)))
            .count(),
        2,
        "the activity and deleteSandboxPod delete the pod once the run ends: {:?}",
        f.requests
    );
    assert!(f.pod.is_none(), "no pod remains");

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
