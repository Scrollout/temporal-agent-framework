//! Worker restart test (T074, User Story 4): a run survives the loss of the agent-runtime worker.
//!
//! Source: specs/001-tracer-bullet/contracts/internal-contracts.md section 1 (`executeInSandbox`
//! heartbeats `lastSeq`; on retry it reattaches to the same pod `run-<runId>`; heartbeat timeout
//! 30 s), section 2 (ingest: duplicate `seq` values are ignored), section 4 (runner JSON lines);
//! spec.md User Story 4 (a worker restart loses no output and repeats none); research.md R5.
//!
//! Approach: the real `RunWorkflow` and the real `RunActivities` run on a Temporal CLI dev
//! server. Fakes on one ephemeral port play the Kubernetes API (Secrets and pods; a real
//! `kube::Client` points at it), the broker token API, and the control-api ingest API.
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

use std::{
    convert::Infallible,
    net::SocketAddr,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use agent_runtime::{
    activities::{
        HEARTBEAT_THROTTLE_INTERVAL, RunActivities,
        sandbox::{ExecuteConfig, SandboxService},
        token::{TokenConfig, TokenService},
    },
    sandbox::pod::{RunnerBackend, SandboxConfig, pod_name},
    workflows::run::{EXECUTE_HEARTBEAT_TIMEOUT, RunInput, RunOutcome, RunState, RunWorkflow},
};
use axum::{
    Json, Router,
    body::{Body, Bytes},
    extract::{Path, State},
    http::{StatusCode, Uri},
    response::{IntoResponse, Response},
    routing::{delete, get, post},
};
use serde_json::{Value, json};
use temporalio_client::{
    Client, ClientOptions, ConnectionOptions, Url, WorkflowDescribeOptions,
    WorkflowGetResultOptions, WorkflowStartOptions,
};
use temporalio_sdk::{
    Runtime, Worker, WorkerOptions,
    testing::{
        EphemeralExe, EphemeralExeVersion, LocalWorkflowEnvironmentOptions, WorkflowEnvironment,
    },
};

const ENV_VAR: &str = "AGENT_RUNTIME_TEST_TEMPORAL";
const NS: &str = "sandbox-ns";
const RUN_ID: &str = "4c7e1f0a-2b3d-4e5f-8a9b-0c1d2e3f4a5b";
const OWNER_ID: &str = "owner-restart";
const PROMPT: &str = "write a long answer";
const INGEST_TOKEN: &str = "ingest-test-token";
const RUN_TOKEN: &str = "rtk_Zx1Qw8Lk3Pa9Vb2Nc7Md4Fe6Gh1Jt5Ry0UiOpAsDf";
const DIGEST: &str = "sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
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

// ---------- fakes: Kubernetes API, broker, control-api ingest ----------

/// The pod `run-<runId>` and its printed runner log.
struct Pod {
    spec: Value,
    printed: Vec<String>,
    exited: bool,
}

#[derive(Default)]
struct Fake {
    pod: Option<Pod>,
    secrets: Vec<String>,
    /// Kubernetes requests, e.g. `POST pods`, `GET log`.
    requests: Vec<String>,
    /// Chunk items of each accepted `POST .../chunks`, in arrival order.
    chunks: Vec<(u64, String)>,
    /// Paths of every ingest call.
    ingest_paths: Vec<String>,
}

type Shared = Arc<Mutex<Fake>>;

fn status_body(code: u16, reason: &str) -> Json<Value> {
    Json(json!({
        "kind": "Status", "apiVersion": "v1", "metadata": {}, "status": "Failure",
        "message": "fake", "reason": reason, "code": code
    }))
}

async fn secret_create(State(s): State<Shared>, Json(body): Json<Value>) -> Response {
    let mut f = s.lock().unwrap();
    f.requests.push("POST secrets".to_owned());
    let name = body["metadata"]["name"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    if f.secrets.contains(&name) {
        return (StatusCode::CONFLICT, status_body(409, "AlreadyExists")).into_response();
    }
    f.secrets.push(name);
    (StatusCode::CREATED, Json(body)).into_response()
}

async fn secret_delete(
    State(s): State<Shared>,
    Path((_ns, name)): Path<(String, String)>,
) -> Response {
    let mut f = s.lock().unwrap();
    f.requests.push("DELETE secret".to_owned());
    let before = f.secrets.len();
    f.secrets.retain(|n| *n != name);
    if f.secrets.len() == before {
        return (StatusCode::NOT_FOUND, status_body(404, "NotFound")).into_response();
    }
    Json(json!({"kind": "Status", "apiVersion": "v1", "metadata": {}, "status": "Success"}))
        .into_response()
}

async fn pod_create(State(s): State<Shared>, Json(body): Json<Value>) -> Response {
    let mut f = s.lock().unwrap();
    f.requests.push("POST pods".to_owned());
    if f.pod.is_some() {
        return (StatusCode::CONFLICT, status_body(409, "AlreadyExists")).into_response();
    }
    f.pod = Some(Pod {
        spec: body.clone(),
        printed: Vec::new(),
        exited: false,
    });
    (StatusCode::CREATED, Json(body)).into_response()
}

fn container_status(state: Value) -> Value {
    json!({
        "name": "runner", "ready": true, "restartCount": 0,
        "image": format!("registry.example.test/runner@{DIGEST}"), "imageID": "",
        "state": state
    })
}

/// The pod runs as soon as it exists, until the runner exits.
async fn pod_get(State(s): State<Shared>, Path((_ns, name)): Path<(String, String)>) -> Response {
    let mut f = s.lock().unwrap();
    f.requests.push(format!("GET pod {name}"));
    let Some(pod) = &f.pod else {
        return (StatusCode::NOT_FOUND, status_body(404, "NotFound")).into_response();
    };
    let status = if pod.exited {
        json!({"phase": "Succeeded", "containerStatuses": [container_status(
            json!({"terminated": {"exitCode": 0, "reason": "Completed"}})
        )]})
    } else {
        json!({"phase": "Running", "containerStatuses": [container_status(
            json!({"running": {"startedAt": "2026-12-10T10:00:00Z"}})
        )]})
    };
    let mut body = pod.spec.clone();
    body["status"] = status;
    Json(body).into_response()
}

async fn pod_delete(
    State(s): State<Shared>,
    Path((_ns, name)): Path<(String, String)>,
) -> Response {
    let mut f = s.lock().unwrap();
    f.requests.push(format!("DELETE pod {name}"));
    match f.pod.take() {
        Some(pod) => Json(pod.spec).into_response(),
        None => (StatusCode::NOT_FOUND, status_body(404, "NotFound")).into_response(),
    }
}

/// `follow=true`: every line printed so far, then new lines until the runner exits or the pod
/// is deleted.
async fn pod_log(State(s): State<Shared>) -> Response {
    {
        let mut f = s.lock().unwrap();
        f.requests.push("GET log".to_owned());
        if f.pod.is_none() {
            return (StatusCode::NOT_FOUND, status_body(404, "NotFound")).into_response();
        }
    }
    let stream = futures::stream::unfold((0usize, s), |(next, s)| async move {
        loop {
            {
                let f = s.lock().unwrap();
                let pod = f.pod.as_ref()?;
                if let Some(line) = pod.printed.get(next) {
                    let bytes = Bytes::from(format!("{line}\n"));
                    return Some((Ok::<_, Infallible>(bytes), (next + 1, s.clone())));
                }
                if pod.exited {
                    return None;
                }
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    });
    Response::builder()
        .status(StatusCode::OK)
        .header("content-type", "text/plain")
        .body(Body::from_stream(stream))
        .unwrap()
}

async fn broker_issue() -> Response {
    (
        StatusCode::CREATED,
        Json(json!({"token": RUN_TOKEN, "expiresAt": "2030-01-01T00:00:00Z"})),
    )
        .into_response()
}

async fn broker_revoke() -> StatusCode {
    StatusCode::NO_CONTENT
}

/// control-api ingest: records chunk items; answers `204`.
async fn ingest(State(s): State<Shared>, uri: Uri, body: Bytes) -> StatusCode {
    let mut f = s.lock().unwrap();
    let path = uri.path().to_owned();
    if path.ends_with("/chunks") {
        let body: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
        for item in body["items"].as_array().cloned().unwrap_or_default() {
            f.chunks.push((
                item["seq"].as_u64().expect("seq"),
                item["text"].as_str().expect("text").to_owned(),
            ));
        }
    }
    f.ingest_paths.push(path);
    StatusCode::NO_CONTENT
}

async fn serve(fake: Shared) -> SocketAddr {
    let app = Router::new()
        .route("/api/v1/namespaces/{ns}/secrets", post(secret_create))
        .route(
            "/api/v1/namespaces/{ns}/secrets/{name}",
            delete(secret_delete),
        )
        .route("/api/v1/namespaces/{ns}/pods", post(pod_create))
        .route(
            "/api/v1/namespaces/{ns}/pods/{name}",
            get(pod_get).delete(pod_delete),
        )
        .route("/api/v1/namespaces/{ns}/pods/{name}/log", get(pod_log))
        .route("/internal/v1/run-tokens", post(broker_issue))
        .route("/internal/v1/run-tokens/{run_id}", delete(broker_revoke))
        .route("/internal/v1/runs/{id}/{what}", post(ingest))
        .with_state(fake);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    addr
}

impl Fake {
    fn print_chunks(&mut self, seqs: std::ops::RangeInclusive<u32>) {
        let pod = self.pod.as_mut().expect("the pod exists");
        for seq in seqs {
            pod.printed
                .push(json!({"type": "chunk", "seq": seq, "text": text(seq)}).to_string());
        }
    }

    fn print_done(&mut self) {
        let pod = self.pod.as_mut().expect("the pod exists");
        pod.printed.push(json!({"type": "done"}).to_string());
        pod.exited = true;
    }

    fn count(&self, request: &str) -> usize {
        self.requests.iter().filter(|r| *r == request).count()
    }
}

fn text(seq: u32) -> String {
    format!("word{seq} ")
}

// ---------- workers ----------

/// The worker's activities, built on the fakes. Each worker builds its own, as a new process
/// does.
fn activities(fake_addr: SocketAddr) -> RunActivities {
    let mut kube_config = kube::Config::new(format!("http://{fake_addr}").parse().unwrap());
    kube_config.default_retry = false;
    let kube = kube::Client::try_from(kube_config).unwrap();
    let tokens = TokenService::new(
        &TokenConfig {
            broker_url: format!("http://{fake_addr}"),
            sandbox_namespace: NS.to_owned(),
            secret_prefix: String::new(),
        },
        kube.clone(),
    )
    .unwrap();
    let sandbox = SandboxConfig {
        namespace: NS.to_owned(),
        image: format!("registry.example.test/runner@{DIGEST}"),
        runtime_class: "kata-qemu-runtime-rs".to_owned(),
        cpu_request: "100m".to_owned(),
        cpu_limit: "1".to_owned(),
        memory_request: "128Mi".to_owned(),
        memory_limit: "512Mi".to_owned(),
        anthropic_base_url: "http://broker.test:8080".to_owned(),
        model: "test-model".to_owned(),
        backend: RunnerBackend::MessagesApi,
        run_as_user: 65532,
        probe_egress_url: None,
    };
    let execute = ExecuteConfig {
        ingest_url: format!("http://{fake_addr}"),
        ingest_token: INGEST_TOKEN.to_owned(),
        pod_start_timeout: Duration::from_secs(10),
        pod_poll_interval: Duration::from_millis(50),
        batch_max_chunks: 4,
        batch_max_delay: Duration::from_millis(50),
        heartbeat_interval: Duration::from_millis(200),
    };
    RunActivities::new(tokens, SandboxService::new(sandbox, execute, kube).unwrap())
}

/// Same registration as the production worker (`cmd/worker/main.rs`).
fn worker_options(task_queue: &str, fake_addr: SocketAddr) -> WorkerOptions {
    WorkerOptions::new(task_queue)
        .register_workflow::<RunWorkflow>()
        .expect("register RunWorkflow")
        .register_activities(activities(fake_addr))
        .max_heartbeat_throttle_interval(HEARTBEAT_THROTTLE_INTERVAL)
        .build()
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

// ---------- test ----------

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

fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

async fn wait_for(what: &str, limit: Duration, mut ready: impl FnMut() -> bool) {
    let deadline = Instant::now() + limit;
    while !ready() {
        assert!(Instant::now() < deadline, "timed out waiting for: {what}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// `lastSeq` in the heartbeat details that the server holds for the running `executeInSandbox`.
async fn server_heartbeat<W: temporalio_common::HasWorkflowDefinition>(
    handle: &temporalio_client::WorkflowHandle<Client, W>,
) -> Option<u32> {
    let description = handle
        .describe(WorkflowDescribeOptions::default())
        .await
        .ok()?;
    let activity = description
        .raw_description
        .pending_activities
        .iter()
        .find(|a| {
            a.activity_type
                .as_ref()
                .is_some_and(|t| t.name == "executeInSandbox")
        })?;
    let payload = activity.heartbeat_details.as_ref()?.payloads.first()?;
    serde_json::from_slice(&payload.data).ok()
}

/// `(attempt, identity, last failure)` of the `ActivityTaskStarted` event of `executeInSandbox`.
async fn execute_started<W: temporalio_common::HasWorkflowDefinition>(
    handle: &temporalio_client::WorkflowHandle<Client, W>,
) -> (u64, String, Value) {
    let json = handle
        .fetch_history(Default::default())
        .to_json()
        .await
        .expect("history");
    let history: Value = serde_json::from_slice(&json).expect("history JSON");
    let events = history["events"].as_array().expect("events");
    let scheduled = events
        .iter()
        .find(|e| {
            e["attributes"]["ActivityTaskScheduledEventAttributes"]["activity_type"]["name"]
                == "executeInSandbox"
        })
        .and_then(|e| e["event_id"].as_u64())
        .expect("executeInSandbox scheduled");
    let started = events
        .iter()
        .map(|e| &e["attributes"]["ActivityTaskStartedEventAttributes"])
        .find(|a| a["scheduled_event_id"].as_u64() == Some(scheduled))
        .expect("executeInSandbox started");
    (
        started["attempt"].as_u64().expect("attempt"),
        started["identity"].as_str().unwrap_or_default().to_owned(),
        started["last_failure"].clone(),
    )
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
