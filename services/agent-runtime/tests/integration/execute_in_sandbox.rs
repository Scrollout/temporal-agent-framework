//! Tests of the `executeInSandbox` activity (T046).
//!
//! Source: specs/001-tracer-bullet/contracts/internal-contracts.md section 1 (`executeInSandbox`:
//! creates pod `run-<runId>`, follows its log stream, forwards to control-api with `X-Owner-Id`,
//! heartbeats `lastSeq`, reattaches on retry, a runner `error` line is non-retryable), section 2
//! (ingest API), section 4 (runner JSON lines, `429`/`529` retries inside the runner, exit code);
//! spec.md "Edge Cases" (rate limit: waits and retries within its limits, then completes or fails
//! with a readable reason; a sandbox that cannot start ends `failed` with a readable reason);
//! research.md R5 (log stream, batches, heartbeat, reattach), R14 (no prompt Secret).
//!
//! Approach: no cluster, no Temporal server (same as `token.rs`). `SandboxService::execute` runs
//! against two axum fakes on ephemeral ports:
//! - a Kubernetes API fake (pods: create, get, log, delete), with a real `kube::Client` pointed
//!   at it. Its log endpoint plays a scripted runner output (JSON lines and pauses);
//! - a control-api ingest fake that records every request.
//!
//! The provider rate limit is handled by the runner (contract section 4; tested in
//! `runner/tests/runner.test.ts`). Here it shows as the runner seen from the activity: a silent
//! pause while it waits, then more chunks and `done`, or an `error` line once its limits are used.
//!
//! Assumptions for T054, because the contract does not fix them:
//! - the activity waits for the pod by polling `GET pods/{name}` (no watch; `kube-runtime` is
//!   not a dependency) and reads the log with `follow=true`, container `runner`;
//! - a pod that stays `Pending` past `pod_start_timeout`, or whose container waits with a reason
//!   such as `ErrImagePull`, fails the activity with a message that says the sandbox did not
//!   start and names the Kubernetes reason;
//! - the activity does not call the ingest `state` endpoint: the workflow reports the final
//!   state through `reportState`;
//! - an ingest `5xx` gives a retryable failure (the retry reattaches and continues).
//!
//! T054 added the `reportState` tests at the end of this file (same ingest fake).

#[path = "../support/span_capture.rs"]
mod span_capture;

use std::{
    convert::Infallible,
    net::SocketAddr,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use agent_runtime::{
    activities::{
        ExecuteInSandboxInput, ReportStateInput,
        sandbox::{ExecuteConfig, ExecuteEnd, SandboxError, SandboxService},
    },
    sandbox::pod::{PodRequest, RunnerBackend, SandboxConfig, build_pod, pod_name},
    workflows::run::{RunOutcome, RunState},
};
use axum::{
    Json, Router,
    body::{Body, Bytes},
    extract::{Path, Query, State},
    http::{HeaderMap, Method, StatusCode, Uri},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde_json::{Value, json};

const NS: &str = "sandbox-ns";
const RUN_ID: &str = "0b5d6d52-6d0e-4a1f-9a55-3b1c0a0f7e11";
const OWNER_ID: &str = "owner-a";
const PROMPT: &str = "say hello to the sandbox";
const SECRET_NAME: &str = "run-0b5d6d52-6d0e-4a1f-9a55-3b1c0a0f7e11-token";
const INGEST_TOKEN: &str = "ingest-test-token";
const DIGEST: &str = "sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

const POD_START_TIMEOUT: Duration = Duration::from_secs(2);
/// A new pod is `Pending` for this long, then `Running` (unless the script says otherwise).
const PENDING_FOR: Duration = Duration::from_millis(200);
const HEARTBEAT_INTERVAL: Duration = Duration::from_millis(100);
/// Upper bound for one `execute` call; a hang fails the test.
const EXECUTE_TIMEOUT: Duration = Duration::from_secs(20);

// ---------- Kubernetes API fake ----------

/// How the pod starts.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Start {
    /// `Pending` for `PENDING_FOR`, then `Running`.
    Runs,
    /// `Pending` forever; the container waits with this reason.
    Waiting(&'static str),
    /// `Pending` forever with no reason (e.g. no node fits).
    Never,
}

/// One step of the scripted runner output.
#[derive(Clone)]
enum Step {
    Line(String),
    Pause(Duration),
}

fn chunk(seq: u32, text: &str) -> Step {
    Step::Line(json!({"type": "chunk", "seq": seq, "text": text}).to_string())
}

fn done() -> Step {
    Step::Line(json!({"type": "done"}).to_string())
}

fn error_line(reason: &str) -> Step {
    Step::Line(json!({"type": "error", "reason": reason}).to_string())
}

struct Kube {
    start: Start,
    steps: Vec<Step>,
    exit_code: i32,
    /// Status for `POST pods`; `None` = normal behaviour.
    create_status: Option<u16>,
    /// The stored pod and when it was created.
    pod: Option<(Value, Instant)>,
    /// The log stream was played to the end: the runner process has exited.
    exited: bool,
    created: Vec<Value>,
    requests: Vec<String>,
}

impl Kube {
    fn new(start: Start, steps: Vec<Step>, exit_code: i32) -> Self {
        Self {
            start,
            steps,
            exit_code,
            create_status: None,
            pod: None,
            exited: false,
            created: Vec::new(),
            requests: Vec::new(),
        }
    }

    fn running(&self) -> bool {
        match (&self.pod, self.start) {
            (Some((_, at)), Start::Runs) => at.elapsed() >= PENDING_FOR,
            _ => false,
        }
    }
}

type SharedKube = Arc<Mutex<Kube>>;

fn status_body(code: u16, reason: &str, message: &str) -> Json<Value> {
    Json(json!({
        "kind": "Status", "apiVersion": "v1", "metadata": {}, "status": "Failure",
        "message": message, "reason": reason, "code": code
    }))
}

fn container_status(state: Value) -> Value {
    json!({
        "name": "runner", "ready": false, "restartCount": 0,
        "image": format!("registry.example.test/runner@{DIGEST}"), "imageID": "",
        "state": state
    })
}

async fn pod_create(
    State(s): State<SharedKube>,
    Path(ns): Path<String>,
    Json(body): Json<Value>,
) -> (StatusCode, Json<Value>) {
    let mut k = s.lock().unwrap();
    k.requests.push(format!("POST pods {ns}"));
    k.created.push(body.clone());
    if let Some(code) = k.create_status {
        return (
            StatusCode::from_u16(code).unwrap(),
            status_body(code, "Forbidden", "pods is forbidden"),
        );
    }
    if k.pod.is_some() {
        return (
            StatusCode::CONFLICT,
            status_body(409, "AlreadyExists", "pod already exists"),
        );
    }
    k.pod = Some((body.clone(), Instant::now()));
    (StatusCode::CREATED, Json(body))
}

async fn pod_get(
    State(s): State<SharedKube>,
    Path((ns, name)): Path<(String, String)>,
) -> (StatusCode, Json<Value>) {
    let mut k = s.lock().unwrap();
    k.requests.push(format!("GET pod {ns} {name}"));
    let Some((pod, _)) = k.pod.clone() else {
        return (
            StatusCode::NOT_FOUND,
            status_body(404, "NotFound", "pod not found"),
        );
    };
    let status = if k.exited {
        let phase = if k.exit_code == 0 {
            "Succeeded"
        } else {
            "Failed"
        };
        json!({"phase": phase, "containerStatuses": [container_status(
            json!({"terminated": {"exitCode": k.exit_code, "reason": "Completed"}})
        )]})
    } else if k.running() {
        json!({"phase": "Running", "containerStatuses": [container_status(
            json!({"running": {"startedAt": "2026-12-09T10:00:00Z"}})
        )]})
    } else {
        match k.start {
            Start::Waiting(reason) => json!({"phase": "Pending", "containerStatuses": [
                container_status(json!({"waiting": {"reason": reason, "message": "fake"}}))
            ]}),
            _ => json!({"phase": "Pending"}),
        }
    };
    let mut pod = pod;
    pod["status"] = status;
    (StatusCode::OK, Json(pod))
}

async fn pod_delete(
    State(s): State<SharedKube>,
    Path((ns, name)): Path<(String, String)>,
) -> (StatusCode, Json<Value>) {
    let mut k = s.lock().unwrap();
    k.requests.push(format!("DELETE pod {ns} {name}"));
    let Some((pod, _)) = k.pod.take() else {
        return (
            StatusCode::NOT_FOUND,
            status_body(404, "NotFound", "pod not found"),
        );
    };
    (StatusCode::OK, Json(pod))
}

#[derive(serde::Deserialize)]
struct LogQuery {
    follow: Option<bool>,
    container: Option<String>,
}

/// Plays the script. Like the real API: `400` while the container has not started, and the
/// stream ends when the pod is deleted.
async fn pod_log(
    State(s): State<SharedKube>,
    Path((ns, name)): Path<(String, String)>,
    Query(q): Query<LogQuery>,
) -> Response {
    let steps = {
        let mut k = s.lock().unwrap();
        k.requests.push(format!(
            "GET log {ns} {name} follow={} container={}",
            q.follow.unwrap_or(false),
            q.container.as_deref().unwrap_or("")
        ));
        if k.pod.is_none() {
            return (
                StatusCode::NOT_FOUND,
                status_body(404, "NotFound", "pod not found"),
            )
                .into_response();
        }
        if !k.running() && !k.exited {
            return (
                StatusCode::BAD_REQUEST,
                status_body(
                    400,
                    "BadRequest",
                    "container \"runner\" is waiting to start",
                ),
            )
                .into_response();
        }
        k.steps.clone()
    };
    let stream = futures::stream::unfold(
        (steps.into_iter(), s.clone()),
        |(mut steps, s)| async move {
            loop {
                // The stream ends when the pod is deleted.
                s.lock().unwrap().pod.as_ref()?;
                match steps.next() {
                    Some(Step::Pause(d)) => tokio::time::sleep(d).await,
                    Some(Step::Line(line)) => {
                        let bytes = Bytes::from(format!("{line}\n"));
                        return Some((Ok::<_, Infallible>(bytes), (steps, s)));
                    }
                    None => {
                        s.lock().unwrap().exited = true;
                        return None;
                    }
                }
            }
        },
    );
    Response::builder()
        .status(StatusCode::OK)
        .header("content-type", "text/plain")
        .body(Body::from_stream(stream))
        .unwrap()
}

async fn kube_other(State(s): State<SharedKube>, method: Method, uri: Uri) -> StatusCode {
    s.lock()
        .unwrap()
        .requests
        .push(format!("UNEXPECTED {method} {uri}"));
    StatusCode::NOT_FOUND
}

// ---------- control-api ingest fake ----------

#[derive(Debug, Clone)]
struct IngestCall {
    path: String,
    authorization: Option<String>,
    owner: Option<String>,
    body: Value,
}

#[derive(Default)]
struct Ingest {
    /// Status for every call; `None` = 204.
    status: Option<u16>,
    /// T124: `chunks` calls after this many accepted ones get `409` (the run has ended).
    chunks_409_after: Option<usize>,
    /// T125: body of a `200` answer to `state` (the stored final state); `None` = `204`.
    state_answer: Option<Value>,
    calls: Vec<IngestCall>,
}

type SharedIngest = Arc<Mutex<Ingest>>;

async fn ingest_any(
    State(s): State<SharedIngest>,
    uri: Uri,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let header = |name: &str| {
        headers
            .get(name)
            .map(|v| v.to_str().unwrap_or_default().to_owned())
    };
    let mut i = s.lock().unwrap();
    i.calls.push(IngestCall {
        path: uri.path().to_owned(),
        authorization: header("authorization"),
        owner: header("x-owner-id"),
        body: serde_json::from_slice(&body).unwrap_or(Value::Null),
    });
    if let Some(status) = i.status {
        return StatusCode::from_u16(status).unwrap().into_response();
    }
    let path = uri.path();
    if let Some(after) = i.chunks_409_after
        && path.ends_with("/chunks")
    {
        let n = i
            .calls
            .iter()
            .filter(|c| c.path.ends_with("/chunks"))
            .count();
        if n > after {
            return StatusCode::CONFLICT.into_response();
        }
    }
    if let Some(answer) = i.state_answer.clone()
        && path.ends_with("/state")
    {
        return (StatusCode::OK, Json(answer)).into_response();
    }
    StatusCode::NO_CONTENT.into_response()
}

// ---------- fixture ----------

async fn serve(app: Router) -> SocketAddr {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    addr
}

fn sandbox_config() -> SandboxConfig {
    SandboxConfig {
        namespace: NS.to_owned(),
        image: format!("registry.example.test/runner@{DIGEST}"),
        runtime_class: "kata-qemu-runtime-rs".to_owned(),
        cpu_request: "100m".to_owned(),
        cpu_limit: "1".to_owned(),
        memory_request: "128Mi".to_owned(),
        memory_limit: "512Mi".to_owned(),
        ephemeral_storage_limit: "1Gi".to_owned(),
        state_size_limit: "256Mi".to_owned(),
        active_deadline_seconds: 3900,
        anthropic_base_url: "http://broker.test:8080".to_owned(),
        model: "test-model".to_owned(),
        backend: RunnerBackend::MessagesApi,
        run_as_user: 65532,
        probe_egress_url: None,
        runner_limits: Default::default(),
    }
}

fn input() -> ExecuteInSandboxInput {
    ExecuteInSandboxInput {
        run_id: RUN_ID.to_owned(),
        owner_id: OWNER_ID.to_owned(),
        prompt: PROMPT.to_owned(),
        secret_name: SECRET_NAME.to_owned(),
    }
}

struct Fixture {
    service: SandboxService,
    kube: SharedKube,
    ingest: SharedIngest,
    heartbeats: Arc<Mutex<Vec<u32>>>,
}

impl Fixture {
    async fn new(kube: Kube) -> Self {
        Self::metered(kube, None).await
    }

    /// Like [`new`](Self::new), with the meter that receives the sandbox metrics (T157).
    async fn metered(kube: Kube, meter: Option<&telemetry::RedactingMeter>) -> Self {
        let kube = Arc::new(Mutex::new(kube));
        let ingest = Arc::new(Mutex::new(Ingest::default()));
        let kube_addr = serve(
            Router::new()
                .route("/api/v1/namespaces/{ns}/pods", post(pod_create))
                .route(
                    "/api/v1/namespaces/{ns}/pods/{name}",
                    get(pod_get).delete(pod_delete),
                )
                .route("/api/v1/namespaces/{ns}/pods/{name}/log", get(pod_log))
                .fallback(kube_other)
                .with_state(kube.clone()),
        )
        .await;
        let ingest_addr = serve(
            Router::new()
                .fallback(ingest_any)
                .with_state(ingest.clone()),
        )
        .await;
        let mut kube_config = kube::Config::new(format!("http://{kube_addr}").parse().unwrap());
        // The kube client retries 429, 503 and 504 by default; the tests count calls.
        kube_config.default_retry = false;
        let client = kube::Client::try_from(kube_config).unwrap();
        let execute = ExecuteConfig {
            ingest_url: format!("http://{ingest_addr}"),
            ingest_token: INGEST_TOKEN.to_owned(),
            pod_start_timeout: POD_START_TIMEOUT,
            pod_poll_interval: Duration::from_millis(50),
            batch_max_chunks: 2,
            batch_max_delay: Duration::from_millis(100),
            heartbeat_interval: HEARTBEAT_INTERVAL,
        };
        let service = match meter {
            Some(meter) => SandboxService::with_meter(sandbox_config(), execute, client, meter),
            None => SandboxService::new(sandbox_config(), execute, client),
        };
        Self {
            service: service.unwrap(),
            kube,
            ingest,
            heartbeats: Arc::new(Mutex::new(Vec::new())),
        }
    }

    /// Adds the pod of an earlier attempt, already running.
    fn with_existing_pod(self) -> Self {
        let pod = build_pod(
            &sandbox_config(),
            &PodRequest {
                run_id: RUN_ID.to_owned(),
                token_secret_name: SECRET_NAME.to_owned(),
                prompt: PROMPT.to_owned(),
            },
        );
        let started = Instant::now() - Duration::from_secs(10);
        self.kube.lock().unwrap().pod = Some((serde_json::to_value(pod).unwrap(), started));
        self
    }

    async fn execute(&self, after_seq: u32) -> Result<ExecuteEnd, SandboxError> {
        let beats = self.heartbeats.clone();
        let heartbeat = move |seq: u32| beats.lock().unwrap().push(seq);
        tokio::time::timeout(
            EXECUTE_TIMEOUT,
            self.service.execute(&input(), after_seq, &heartbeat),
        )
        .await
        .expect("executeInSandbox must not hang")
    }

    fn deletes(&self) -> usize {
        self.kube_requests()
            .iter()
            .filter(|r| r.starts_with("DELETE"))
            .count()
    }

    fn ingest_calls(&self) -> Vec<IngestCall> {
        self.ingest.lock().unwrap().calls.clone()
    }

    /// All forwarded chunks as `(seq, text)`, in the order they arrived.
    fn forwarded(&self) -> Vec<(u64, String)> {
        self.ingest_calls()
            .iter()
            .filter(|c| c.path.ends_with("/chunks"))
            .flat_map(|c| c.body["items"].as_array().cloned().unwrap_or_default())
            .map(|item| {
                (
                    item["seq"].as_u64().expect("seq"),
                    item["text"].as_str().expect("text").to_owned(),
                )
            })
            .collect()
    }

    fn heartbeats(&self) -> Vec<u32> {
        self.heartbeats.lock().unwrap().clone()
    }

    fn kube_requests(&self) -> Vec<String> {
        self.kube.lock().unwrap().requests.clone()
    }
}

fn expected(chunks: &[(u64, &str)]) -> Vec<(u64, String)> {
    chunks.iter().map(|(s, t)| (*s, (*t).to_owned())).collect()
}

/// Every ingest call targets this run's chunks, with the service credential and the owner.
fn assert_ingest_calls_are_authenticated(f: &Fixture) {
    for call in f.ingest_calls() {
        assert_eq!(
            call.path,
            format!("/internal/v1/runs/{RUN_ID}/chunks"),
            "only the chunks endpoint; the workflow reports the state"
        );
        assert_eq!(
            call.authorization.as_deref(),
            Some(format!("Bearer {INGEST_TOKEN}").as_str())
        );
        assert_eq!(call.owner.as_deref(), Some(OWNER_ID), "X-Owner-Id");
    }
}

fn assert_non_decreasing(values: &[u32]) {
    assert!(
        values.windows(2).all(|w| w[0] <= w[1]),
        "heartbeat lastSeq never goes down: {values:?}"
    );
}

fn env_of(pod: &Value, name: &str) -> Value {
    pod["spec"]["containers"][0]["env"]
        .as_array()
        .expect("env")
        .iter()
        .find(|e| e["name"] == name)
        .cloned()
        .unwrap_or_else(|| panic!("env {name} is set"))
}

// ---------- happy path ----------

#[tokio::test]
async fn forwards_chunks_in_order_and_completes() {
    let pause = Step::Pause(Duration::from_millis(30));
    let f = Fixture::new(Kube::new(
        Start::Runs,
        vec![
            chunk(1, "Hel"),
            chunk(2, "lo "),
            pause.clone(),
            chunk(3, "from "),
            chunk(4, "the "),
            pause,
            chunk(5, "sandbox"),
            done(),
        ],
        0,
    ))
    .await;

    f.execute(0).await.expect("runner printed done: completed");

    assert_eq!(
        f.forwarded(),
        expected(&[
            (1, "Hel"),
            (2, "lo "),
            (3, "from "),
            (4, "the "),
            (5, "sandbox")
        ]),
        "every chunk forwarded once, in seq order"
    );
    assert_ingest_calls_are_authenticated(&f);
    let beats = f.heartbeats();
    assert_non_decreasing(&beats);
    assert_eq!(beats.last(), Some(&5), "the last heartbeat carries lastSeq");

    // One pod, from the pod builder, with the prompt as a literal and the token by reference.
    let created = f.kube.lock().unwrap().created.clone();
    assert_eq!(created.len(), 1, "one pod create");
    let pod = &created[0];
    assert_eq!(pod["metadata"]["name"], pod_name(RUN_ID));
    assert_eq!(pod["metadata"]["namespace"], NS);
    assert_eq!(env_of(pod, "RUN_PROMPT")["value"], PROMPT);
    assert_eq!(
        env_of(pod, "ANTHROPIC_API_KEY")["valueFrom"]["secretKeyRef"]["name"],
        SECRET_NAME
    );
    let requests = f.kube_requests();
    assert!(
        requests
            .iter()
            .any(|r| r.contains("GET log") && r.contains("follow=true") && r.contains("runner")),
        "follows the runner log: {requests:?}"
    );
    assert!(
        !requests.iter().any(|r| r.contains("UNEXPECTED")),
        "no other Kubernetes call (no prompt Secret): {requests:?}"
    );
}

// ---------- provider rate limit ----------

#[tokio::test]
async fn waits_while_the_runner_retries_a_rate_limit_then_completes() {
    // The runner got 429, waits, and retries (contract section 4). It prints nothing meanwhile.
    let f = Fixture::new(Kube::new(
        Start::Runs,
        vec![
            chunk(1, "first "),
            Step::Pause(Duration::from_millis(1200)),
            chunk(2, "second"),
            done(),
        ],
        0,
    ))
    .await;

    f.execute(0).await.expect("completes after the wait");

    assert_eq!(f.forwarded(), expected(&[(1, "first "), (2, "second")]));
    assert_ingest_calls_are_authenticated(&f);
    let beats = f.heartbeats();
    assert_non_decreasing(&beats);
    let during_wait = beats.iter().filter(|&&s| s == 1).count();
    assert!(
        during_wait >= 3,
        "keeps heartbeating while the runner is silent (every {HEARTBEAT_INTERVAL:?}): {beats:?}"
    );
    assert_eq!(beats.last(), Some(&2));
}

#[tokio::test]
async fn rate_limit_beyond_the_runner_limits_fails_with_its_reason() {
    let reason = "the model provider is rate limiting requests; gave up after 5 attempts in 40 s";
    let f = Fixture::new(Kube::new(
        Start::Runs,
        vec![
            chunk(1, "partial"),
            Step::Pause(Duration::from_millis(300)),
            error_line(reason),
        ],
        1,
    ))
    .await;

    let err = f.execute(0).await.expect_err("runner printed error");
    assert!(!err.retryable, "a runner error line is non-retryable");
    assert!(
        err.message.contains(reason),
        "readable reason from the runner: {err}"
    );
    assert!(!err.message.contains(PROMPT), "no prompt in the reason");
    assert!(!err.message.contains(SECRET_NAME), "no Secret name");

    assert_eq!(
        f.forwarded(),
        expected(&[(1, "partial")]),
        "output before the error is kept"
    );
    assert_ingest_calls_are_authenticated(&f);
    assert_eq!(f.heartbeats().last(), Some(&1));
}

// ---------- sandbox cannot start ----------

#[tokio::test]
async fn a_container_that_cannot_start_fails_with_a_readable_reason() {
    let f = Fixture::new(Kube::new(Start::Waiting("ErrImagePull"), vec![done()], 0)).await;

    let started = Instant::now();
    let err = f.execute(0).await.expect_err("the sandbox did not start");
    assert!(
        started.elapsed() < POD_START_TIMEOUT + Duration::from_secs(3),
        "fails within the start timeout"
    );
    let text = err.message.to_lowercase();
    assert!(text.contains("sandbox"), "says the sandbox failed: {err}");
    assert!(text.contains("start"), "says it did not start: {err}");
    assert!(
        err.message.contains("ErrImagePull"),
        "names the reason: {err}"
    );
    assert!(!err.message.contains(PROMPT), "no prompt in the reason");
    assert!(f.forwarded().is_empty(), "nothing forwarded");
}

#[tokio::test]
async fn a_pod_that_stays_pending_fails_after_the_start_timeout() {
    let f = Fixture::new(Kube::new(Start::Never, vec![done()], 0)).await;

    let started = Instant::now();
    let err = f.execute(0).await.expect_err("the sandbox did not start");
    let took = started.elapsed();
    assert!(
        took >= POD_START_TIMEOUT,
        "waits the configured start timeout: {took:?}"
    );
    assert!(
        took < POD_START_TIMEOUT + Duration::from_secs(3),
        "then fails: {took:?}"
    );
    let text = err.message.to_lowercase();
    assert!(
        text.contains("sandbox") && text.contains("start"),
        "readable: {err}"
    );
    assert!(f.forwarded().is_empty(), "nothing forwarded");
}

#[tokio::test]
async fn a_rejected_pod_create_fails_with_a_readable_reason() {
    let mut kube = Kube::new(Start::Runs, vec![done()], 0);
    kube.create_status = Some(403);
    let f = Fixture::new(kube).await;

    let err = f.execute(0).await.expect_err("pod create rejected");
    let text = err.message.to_lowercase();
    assert!(
        text.contains("sandbox") && text.contains("start"),
        "readable: {err}"
    );
    assert!(!err.message.contains(PROMPT), "no prompt in the reason");
    assert!(f.forwarded().is_empty(), "nothing forwarded");
}

// ---------- retry ----------

#[tokio::test]
async fn a_retry_reattaches_and_forwards_only_chunks_after_the_heartbeat() {
    // The log of a restarted follow replays the whole output.
    let f = Fixture::new(Kube::new(
        Start::Runs,
        vec![
            chunk(1, "one "),
            chunk(2, "two "),
            chunk(3, "three"),
            done(),
        ],
        0,
    ))
    .await
    .with_existing_pod();

    f.execute(2)
        .await
        .expect("reattached to the existing pod and completed");

    assert_eq!(
        f.forwarded(),
        expected(&[(3, "three")]),
        "chunks up to the heartbeat lastSeq are not sent again"
    );
    assert_ingest_calls_are_authenticated(&f);
    assert_eq!(f.heartbeats().last(), Some(&3));
    let requests = f.kube_requests();
    assert_eq!(
        requests.iter().filter(|r| r.starts_with("DELETE")).count(),
        0,
        "the activity never deletes the pod; `deleteSandboxPod` does (T159): {requests:?}"
    );
    assert!(
        f.kube.lock().unwrap().created.len() <= 1,
        "at most one create attempt (it gets 409)"
    );
}

/// T111 (FR-016, constitution VII): sandbox work and state reports run in a span with the run ID.
#[tokio::test]
async fn sandbox_activities_run_in_a_span_with_the_run_id() {
    let capture = span_capture::SpanCapture::default();
    let _guard = capture.install();
    let f = Fixture::new(Kube::new(Start::Runs, vec![chunk(1, "one"), done()], 0)).await;
    capture.rearm();

    f.execute(0).await.expect("completed");

    assert!(
        capture.run_ids().contains(&RUN_ID.to_owned()),
        "span with run_id: {:?}",
        capture.run_ids()
    );
}

/// A credential-shaped value inside a reason: logs must never show it.
const SECRET_IN_REASON: &str = "sk-ant-api03-AbCdEfGhIjKlMnOpQrStUvWxYz0123456789";

/// Events with this message, from the span capture.
fn events_with(
    capture: &span_capture::SpanCapture,
    message: &str,
) -> Vec<span_capture::EventFields> {
    capture
        .events()
        .into_iter()
        .filter(|e| e.get("message").map(String::as_str) == Some(message))
        .collect()
}

/// T185 (FR-016, constitution VII): the readable reason of a runner `error` line is in the log,
/// redacted (no credential-shaped value).
#[tokio::test]
async fn a_runner_error_logs_its_reason_redacted() {
    let capture = span_capture::SpanCapture::default();
    let _guard = capture.install();
    let reason = format!("The model is overloaded; key {SECRET_IN_REASON} was refused");
    let f = Fixture::new(Kube::new(Start::Runs, vec![error_line(&reason)], 0)).await;
    capture.rearm();

    f.execute(0).await.expect_err("runner error");

    let events = events_with(&capture, "runner reported an error");
    assert_eq!(events.len(), 1, "{:?}", capture.events());
    let logged = events[0].get("reason").expect("reason field");
    assert!(logged.contains("The model is overloaded"), "{logged}");
    assert!(logged.contains("was refused"), "{logged}");
    assert!(
        !logged.contains("sk-ant-"),
        "credential in the log: {logged}"
    );
    assert!(
        capture.run_ids().contains(&RUN_ID.to_owned()),
        "in the run span"
    );
}

/// T185: `reportState` logs the failure reason of a failed run, redacted.
#[tokio::test]
async fn report_state_logs_the_failure_reason_redacted() {
    let capture = span_capture::SpanCapture::default();
    let _guard = capture.install();
    let f = Fixture::new(Kube::new(Start::Runs, vec![], 0)).await;
    capture.rearm();

    let reason = format!("The run failed in its sandbox: bad key {SECRET_IN_REASON}");
    f.service
        .report_state(&report(RunState::Failed, Some(&reason)))
        .await
        .expect("204");
    f.service
        .report_state(&report(RunState::Completed, None))
        .await
        .expect("204");

    let events = events_with(&capture, "run state reported");
    assert_eq!(events.len(), 2, "{:?}", capture.events());
    let logged = events[0]
        .get("failure_reason")
        .expect("failure_reason field");
    assert!(
        logged.contains("The run failed in its sandbox: bad key"),
        "{logged}"
    );
    assert!(
        !logged.contains("sk-ant-"),
        "credential in the log: {logged}"
    );
    assert!(
        !events[1].contains_key("failure_reason"),
        "no reason for a completed run: {:?}",
        events[1]
    );
}

/// T159: the activity never deletes the pod. Only `RunWorkflow` deletes it, through
/// `deleteSandboxPod`, once the run has ended.
#[tokio::test]
async fn the_pod_stays_when_the_run_completes() {
    let f = Fixture::new(Kube::new(Start::Runs, vec![chunk(1, "one"), done()], 0)).await;
    f.execute(0).await.expect("completed");
    assert!(f.kube.lock().unwrap().pod.is_some(), "the pod stays");
    assert_eq!(f.deletes(), 0, "{:?}", f.kube_requests());
}

#[tokio::test]
async fn the_pod_stays_when_the_run_fails() {
    let f = Fixture::new(Kube::new(
        Start::Runs,
        vec![chunk(1, "one"), error_line("model refused")],
        1,
    ))
    .await;
    f.execute(0).await.expect_err("failed");
    assert!(f.kube.lock().unwrap().pod.is_some(), "the pod stays");
    assert_eq!(f.deletes(), 0, "{:?}", f.kube_requests());
}

/// T159 (T153 case): two live attempts on one run. The old attempt runs on a worker that lost
/// the server; the server timed it out, and the retry follows the same pod. The old attempt
/// reaches `done` first. It must not delete the pod: the retry follows the pod to `done` too,
/// so the workflow sees a completed run. Kubernetes ends a log stream when its pod is deleted.
#[tokio::test]
async fn an_old_attempt_that_ends_first_keeps_the_pod_of_a_live_retry() {
    let f = Arc::new(Fixture::new(Kube::new(Start::Runs, long_answer(), 0)).await);
    let (_keep_old, old_cancel) = tokio::sync::oneshot::channel::<()>();
    let old = {
        let f = f.clone();
        tokio::spawn(async move { f.execute_cancellable(old_cancel).await })
    };
    let deadline = Instant::now() + EXECUTE_TIMEOUT;
    while f.forwarded().len() < 2 {
        assert!(Instant::now() < deadline, "no chunks forwarded");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    // The retry reattaches from the last heartbeat that reached the server.
    let retry = {
        let f = f.clone();
        tokio::spawn(async move { f.execute(1).await })
    };

    let old_end = old.await.unwrap().expect("the old attempt completes");
    assert_eq!(old_end, ExecuteEnd::Done);
    let retry_end = retry
        .await
        .unwrap()
        .expect("the retry completes: the old attempt kept the pod");
    assert_eq!(retry_end, ExecuteEnd::Done);
    assert_eq!(f.deletes(), 0, "{:?}", f.kube_requests());
    assert!(
        f.kube.lock().unwrap().pod.is_some(),
        "the workflow deletes the pod"
    );
    assert_eq!(
        f.kube.lock().unwrap().created.len(),
        1,
        "the retry reattaches, it does not create"
    );
}

#[tokio::test]
async fn a_retryable_error_keeps_the_pod_for_the_retry() {
    let f = Fixture::new(Kube::new(Start::Runs, vec![chunk(1, "one"), done()], 0)).await;
    f.ingest.lock().unwrap().status = Some(503);
    let err = f.execute(0).await.expect_err("chunks not accepted");
    assert!(err.retryable);
    assert_eq!(f.deletes(), 0, "{:?}", f.kube_requests());
    assert!(f.kube.lock().unwrap().pod.is_some(), "the retry reattaches");
}

// ---------- cancellation (T063, `stop`) ----------

/// A runner that streams one chunk every 50 ms for about 10 s.
fn long_answer() -> Vec<Step> {
    let mut steps = Vec::new();
    for seq in 1..=200 {
        steps.push(chunk(seq, "word "));
        steps.push(Step::Pause(Duration::from_millis(50)));
    }
    steps.push(done());
    steps
}

impl Fixture {
    /// Runs `execute_or_cancel`; `cancel` fires the cancellation.
    async fn execute_cancellable(
        &self,
        cancel: tokio::sync::oneshot::Receiver<()>,
    ) -> Result<ExecuteEnd, SandboxError> {
        let beats = self.heartbeats.clone();
        let heartbeat = move |seq: u32| beats.lock().unwrap().push(seq);
        let cancelled = async move {
            let _ = cancel.await;
        };
        tokio::time::timeout(
            EXECUTE_TIMEOUT,
            self.service
                .execute_or_cancel(&input(), 0, &heartbeat, cancelled),
        )
        .await
        .expect("executeInSandbox must not hang")
    }
}

/// T153: a cancel keeps the pod. The activity cannot tell a stop from a cancel that is not a
/// stop (e.g. its attempt timed out while the worker had lost the server, and the retry already
/// reattached). `RunWorkflow` deletes the pod through `deleteSandboxPod` after a stop.
#[tokio::test]
async fn cancel_keeps_the_pod_and_stops_forwarding() {
    let f = Arc::new(Fixture::new(Kube::new(Start::Runs, long_answer(), 0)).await);
    let (cancel, cancelled) = tokio::sync::oneshot::channel();
    let run = {
        let f = f.clone();
        tokio::spawn(async move { f.execute_cancellable(cancelled).await })
    };
    let deadline = Instant::now() + EXECUTE_TIMEOUT;
    while f.forwarded().len() < 3 {
        assert!(Instant::now() < deadline, "no chunks forwarded");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }

    let cancelled_at = Instant::now();
    cancel.send(()).unwrap();
    let end = run.await.unwrap().expect("a cancel is not an error");
    assert!(
        cancelled_at.elapsed() < Duration::from_secs(2),
        "cancel took {:?}",
        cancelled_at.elapsed()
    );
    assert_eq!(end, ExecuteEnd::Cancelled);
    assert!(f.kube.lock().unwrap().pod.is_some(), "the pod stays");
    assert_eq!(f.deletes(), 0, "{:?}", f.kube_requests());

    // Output so far stays; nothing is forwarded after the cancel.
    let forwarded = f.forwarded();
    assert!(forwarded.len() >= 3);
    assert!(forwarded.len() < 200, "the run was cut short");
    let calls = f.ingest_calls().len();
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(
        f.ingest_calls().len(),
        calls,
        "no ingest call after the cancel"
    );
    assert!(
        !f.ingest_calls().iter().any(|c| c.path.ends_with("/state")),
        "the workflow reports the state, not the activity"
    );
}

#[tokio::test]
async fn cancel_before_the_pod_runs_keeps_the_pod() {
    let f = Fixture::new(Kube::new(Start::Never, long_answer(), 0)).await;
    let (cancel, cancelled) = tokio::sync::oneshot::channel();
    let kube = f.kube.clone();
    tokio::spawn(async move {
        // Cancel once the pod exists (it stays Pending).
        while kube.lock().unwrap().pod.is_none() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let _ = cancel.send(());
    });
    let end = f.execute_cancellable(cancelled).await.expect("cancelled");
    assert_eq!(end, ExecuteEnd::Cancelled);
    assert!(f.kube.lock().unwrap().pod.is_some(), "the pod stays");
    assert_eq!(f.deletes(), 0, "{:?}", f.kube_requests());
    assert!(f.forwarded().is_empty());
}

#[tokio::test]
async fn a_run_that_ends_first_is_not_cancelled() {
    let f = Fixture::new(Kube::new(Start::Runs, vec![chunk(1, "one"), done()], 0)).await;
    let (_cancel, cancelled) = tokio::sync::oneshot::channel::<()>();
    let end = f.execute_cancellable(cancelled).await.expect("completed");
    assert_eq!(end, ExecuteEnd::Done);
    assert_eq!(f.forwarded(), expected(&[(1, "one")]));
    assert_eq!(f.deletes(), 0, "{:?}", f.kube_requests());
}

// ---------- the run ended in control-api (T124) ----------

/// A stop stores `stopped` in control-api before the cancel reaches the activity (heartbeat
/// answer, up to 1 s). The next chunk batch then gets `409`. That ends forwarding; it is not a
/// failure. The pod stays; the workflow deletes it (T159).
#[tokio::test]
async fn a_409_on_chunks_ends_forwarding_and_keeps_the_pod() {
    let f = Arc::new(Fixture::new(Kube::new(Start::Runs, long_answer(), 0)).await);
    f.ingest.lock().unwrap().chunks_409_after = Some(2);
    // No cancel arrives: the stop is still on its way to the activity.
    let (_cancel, cancelled) = tokio::sync::oneshot::channel::<()>();

    let end = f
        .execute_cancellable(cancelled)
        .await
        .expect("a 409 on chunks is not a failure");

    assert_eq!(end, ExecuteEnd::RunEnded);
    assert!(f.kube.lock().unwrap().pod.is_some(), "the pod stays");
    assert_eq!(f.deletes(), 0, "{:?}", f.kube_requests());
    let chunk_calls = || {
        f.ingest_calls()
            .iter()
            .filter(|c| c.path.ends_with("/chunks"))
            .count()
    };
    assert_eq!(chunk_calls(), 3, "two accepted batches, then the 409");
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(chunk_calls(), 3, "no chunk call after the 409");
    assert!(
        !f.ingest_calls().iter().any(|c| c.path.ends_with("/state")),
        "the workflow reports the state, not the activity"
    );
}

#[tokio::test]
async fn a_409_on_the_first_batch_also_ends_as_run_ended() {
    let f = Fixture::new(Kube::new(Start::Runs, vec![chunk(1, "one"), done()], 0)).await;
    f.ingest.lock().unwrap().chunks_409_after = Some(0);

    let end = f.execute(0).await.expect("not a failure");

    assert_eq!(end, ExecuteEnd::RunEnded);
    assert!(f.kube.lock().unwrap().pod.is_some(), "the pod stays");
    assert_eq!(f.deletes(), 0, "{:?}", f.kube_requests());
}

/// T118: `deleteSandboxPod` removes the pod that a retryable error left, and is idempotent.
#[tokio::test]
async fn delete_sandbox_pod_removes_a_kept_pod_and_is_idempotent() {
    let f = Fixture::new(Kube::new(Start::Runs, vec![chunk(1, "one"), done()], 0)).await;
    f.ingest.lock().unwrap().status = Some(503);
    f.execute(0).await.expect_err("chunks not accepted");
    assert!(f.kube.lock().unwrap().pod.is_some(), "the pod stays");

    f.service
        .delete_sandbox_pod(RUN_ID)
        .await
        .expect("pod deleted");
    assert!(f.kube.lock().unwrap().pod.is_none(), "no pod remains");
    f.service
        .delete_sandbox_pod(RUN_ID)
        .await
        .expect("a missing pod (404) is success");
    assert_eq!(f.deletes(), 2, "{:?}", f.kube_requests());
}

#[tokio::test]
async fn delete_sandbox_pod_rejects_an_invalid_run_id() {
    let f = Fixture::new(Kube::new(Start::Runs, vec![done()], 0)).await;
    let err = f
        .service
        .delete_sandbox_pod("Bad/Id")
        .await
        .expect_err("invalid run id");
    assert!(!err.retryable);
    assert_eq!(f.deletes(), 0, "no API call: {:?}", f.kube_requests());
}

#[tokio::test]
async fn an_unavailable_control_api_is_retryable() {
    let f = Fixture::new(Kube::new(Start::Runs, vec![chunk(1, "one"), done()], 0)).await;
    f.ingest.lock().unwrap().status = Some(503);

    let err = f.execute(0).await.expect_err("chunks not accepted");
    assert!(err.retryable, "a retry reattaches and continues: {err}");
    assert!(!err.message.contains(INGEST_TOKEN), "no ingest credential");
}

// ---------- metrics (T157) ----------

/// T157 (FR-016, constitution VII): runner events and `executeInSandbox` outcomes are counted.
/// Attributes are fixed and few: no run id, no reason text.
#[tokio::test]
async fn sandbox_activities_emit_event_and_outcome_metrics() {
    use opentelemetry_sdk::metrics::data::{AggregatedMetrics, MetricData};
    use opentelemetry_sdk::metrics::{InMemoryMetricExporter, PeriodicReader, SdkMeterProvider};

    let exporter = InMemoryMetricExporter::default();
    let provider = SdkMeterProvider::builder()
        .with_reader(PeriodicReader::builder(exporter.clone()).build())
        .build();
    let meter = telemetry::RedactingMeter::new(opentelemetry::metrics::MeterProvider::meter(
        &provider,
        "agent-runtime",
    ));
    let never = || tokio::sync::oneshot::channel::<()>();
    let reason = "model refused the request";

    // A run that completes: pod created, 3 chunks, runner `done`.
    let f = Fixture::metered(
        Kube::new(
            Start::Runs,
            vec![chunk(1, "a"), chunk(2, "b"), chunk(3, "c"), done()],
            0,
        ),
        Some(&meter),
    )
    .await;
    let (_keep, cancel) = never();
    f.execute_cancellable(cancel).await.expect("completed");
    // A retry that reattaches and forwards chunk 3 only.
    let f = Fixture::metered(
        Kube::new(
            Start::Runs,
            vec![chunk(1, "a"), chunk(2, "b"), chunk(3, "c"), done()],
            0,
        ),
        Some(&meter),
    )
    .await
    .with_existing_pod();
    f.service
        .execute_or_cancel(&input(), 2, &|_| {}, std::future::pending())
        .await
        .expect("completed");
    // A runner `error` line.
    let f = Fixture::metered(
        Kube::new(Start::Runs, vec![chunk(1, "a"), error_line(reason)], 1),
        Some(&meter),
    )
    .await;
    let (_keep, cancel) = never();
    f.execute_cancellable(cancel)
        .await
        .expect_err("runner error");
    // control-api unavailable: a retryable error.
    let f = Fixture::metered(
        Kube::new(Start::Runs, vec![chunk(1, "a"), done()], 0),
        Some(&meter),
    )
    .await;
    f.ingest.lock().unwrap().status = Some(503);
    let (_keep, cancel) = never();
    f.execute_cancellable(cancel).await.expect_err("retryable");
    // control-api answers `409`: the run has ended there.
    let f = Fixture::metered(
        Kube::new(Start::Runs, vec![chunk(1, "a"), done()], 0),
        Some(&meter),
    )
    .await;
    f.ingest.lock().unwrap().chunks_409_after = Some(0);
    let (_keep, cancel) = never();
    let end = f.execute_cancellable(cancel).await.expect("run ended");
    assert_eq!(end, ExecuteEnd::RunEnded);
    // A cancel that is there before the attempt starts.
    let f = Fixture::metered(Kube::new(Start::Never, vec![done()], 0), Some(&meter)).await;
    let (cancel_now, cancel) = tokio::sync::oneshot::channel();
    cancel_now.send(()).unwrap();
    let end = f.execute_cancellable(cancel).await.expect("cancelled");
    assert_eq!(end, ExecuteEnd::Cancelled);
    // The workflow's pod delete and state report.
    f.service.delete_sandbox_pod(RUN_ID).await.expect("deleted");
    f.service
        .report_state(&report(RunState::Completed, None))
        .await
        .expect("reported");

    provider.force_flush().unwrap();
    let finished = exporter.get_finished_metrics().unwrap();
    let last = finished.last().expect("exported metrics");
    let attrs_of = |attrs: Vec<&opentelemetry::KeyValue>| -> Vec<(String, String)> {
        let mut out: Vec<(String, String)> = attrs
            .iter()
            .map(|kv| (kv.key.as_str().to_owned(), kv.value.to_string()))
            .collect();
        out.sort();
        out
    };
    let mut events: Vec<(String, u64)> = Vec::new();
    let mut chunks = 0;
    let mut outcomes: Vec<(String, String, u64)> = Vec::new();
    let mut timed: Vec<(String, String, u64)> = Vec::new();
    for sm in last.scope_metrics() {
        for m in sm.metrics() {
            match (m.name(), m.data()) {
                ("agent_runtime.sandbox.events", AggregatedMetrics::U64(MetricData::Sum(s))) => {
                    for dp in s.data_points() {
                        let attrs = attrs_of(dp.attributes().collect());
                        assert_eq!(attrs.len(), 1, "one attribute: {attrs:?}");
                        assert_eq!(attrs[0].0, "event");
                        events.push((attrs[0].1.clone(), dp.value()));
                    }
                }
                (
                    "agent_runtime.sandbox.chunks_forwarded",
                    AggregatedMetrics::U64(MetricData::Sum(s)),
                ) => {
                    for dp in s.data_points() {
                        assert_eq!(dp.attributes().count(), 0, "no attributes");
                        chunks += dp.value();
                    }
                }
                (
                    "agent_runtime.activity.executions",
                    AggregatedMetrics::U64(MetricData::Sum(s)),
                ) => {
                    for dp in s.data_points() {
                        let attrs = attrs_of(dp.attributes().collect());
                        assert_eq!(attrs.len(), 2, "bounded attributes: {attrs:?}");
                        outcomes.push((attrs[0].1.clone(), attrs[1].1.clone(), dp.value()));
                    }
                }
                (
                    "agent_runtime.activity.duration",
                    AggregatedMetrics::F64(MetricData::Histogram(h)),
                ) => {
                    for dp in h.data_points() {
                        let attrs = attrs_of(dp.attributes().collect());
                        assert_eq!(attrs.len(), 2, "bounded attributes: {attrs:?}");
                        timed.push((attrs[0].1.clone(), attrs[1].1.clone(), dp.count()));
                    }
                }
                (other, _) => panic!("unexpected metric {other}"),
            }
        }
    }
    events.sort();
    outcomes.sort();
    timed.sort();
    let owned = |v: &[(&str, u64)]| -> Vec<(String, u64)> {
        v.iter().map(|(e, n)| ((*e).to_owned(), *n)).collect()
    };
    assert_eq!(
        events,
        owned(&[
            ("cancelled", 1),
            ("pod_created", 4),
            ("pod_reattached", 1),
            ("run_ended", 1),
            ("runner_done", 2),
            ("runner_error", 1),
        ])
    );
    assert_eq!(chunks, 3 + 1 + 1, "chunks accepted by control-api");
    let expected: Vec<(String, String, u64)> = [
        ("deleteSandboxPod", "ok", 1),
        ("executeInSandbox", "cancelled", 1),
        ("executeInSandbox", "fatal_error", 1),
        ("executeInSandbox", "ok", 3),
        ("executeInSandbox", "retryable_error", 1),
        ("reportState", "ok", 1),
    ]
    .iter()
    .map(|(a, o, n)| ((*a).to_owned(), (*o).to_owned(), *n))
    .collect();
    assert_eq!(outcomes, expected, "(activity, outcome, count)");
    assert_eq!(timed, expected, "each outcome is timed");
    let dump = format!("{finished:?}");
    assert!(!dump.contains(RUN_ID), "metrics carry the run id");
    assert!(!dump.contains(reason), "metrics carry a reason");
}

// ---------- reportState (T054) ----------

fn report(state: RunState, failure_reason: Option<&str>) -> ReportStateInput {
    ReportStateInput {
        run_id: RUN_ID.to_owned(),
        owner_id: OWNER_ID.to_owned(),
        state,
        failure_reason: failure_reason.map(str::to_owned),
    }
}

#[tokio::test]
async fn report_state_posts_the_final_state_with_the_owner() {
    let f = Fixture::new(Kube::new(Start::Runs, vec![], 0)).await;

    f.service
        .report_state(&report(RunState::Failed, Some("renew the credential")))
        .await
        .expect("204");
    f.service
        .report_state(&report(RunState::Completed, None))
        .await
        .expect("204");

    let calls = f.ingest_calls();
    assert_eq!(calls.len(), 2);
    for call in &calls {
        assert_eq!(call.path, format!("/internal/v1/runs/{RUN_ID}/state"));
        assert_eq!(
            call.authorization.as_deref(),
            Some(format!("Bearer {INGEST_TOKEN}").as_str())
        );
        assert_eq!(call.owner.as_deref(), Some(OWNER_ID), "X-Owner-Id");
    }
    assert_eq!(
        calls[0].body,
        json!({"state": "failed", "failureReason": "renew the credential"})
    );
    assert_eq!(
        calls[1].body,
        json!({"state": "completed"}),
        "no failureReason key"
    );
    assert!(f.kube_requests().is_empty(), "no Kubernetes call");
}

#[tokio::test]
async fn report_state_errors_are_classified() {
    let f = Fixture::new(Kube::new(Start::Runs, vec![], 0)).await;
    for (status, retryable) in [(503, true), (429, true), (401, false), (404, false)] {
        f.ingest.lock().unwrap().status = Some(status);
        let err = f
            .service
            .report_state(&report(RunState::Completed, None))
            .await
            .expect_err("not accepted");
        assert_eq!(err.retryable, retryable, "HTTP {status}: {err}");
        assert!(err.message.contains(&status.to_string()), "{err}");
        assert!(!err.message.contains(INGEST_TOKEN), "no ingest credential");
    }
}

/// T125: control-api answers with the stored final state. A stop that control-api stored before
/// the report wins over the reported `completed`.
#[tokio::test]
async fn report_state_returns_the_stored_final_state() {
    let f = Fixture::new(Kube::new(Start::Runs, vec![], 0)).await;
    f.ingest.lock().unwrap().state_answer = Some(json!({"state": "stopped"}));
    let stored = f
        .service
        .report_state(&report(RunState::Completed, None))
        .await
        .expect("200");
    assert_eq!(
        stored,
        Some(RunOutcome {
            state: RunState::Stopped,
            failure_reason: None
        })
    );

    f.ingest.lock().unwrap().state_answer =
        Some(json!({"state": "failed", "failureReason": "renew the credential"}));
    let stored = f
        .service
        .report_state(&report(RunState::Failed, Some("renew the credential")))
        .await
        .expect("200");
    assert_eq!(
        stored,
        Some(RunOutcome {
            state: RunState::Failed,
            failure_reason: Some("renew the credential".to_owned())
        })
    );
}

/// An answer without a usable stored state (an older control-api: `204`; a body that is not a
/// final state) keeps the reported state: `None`.
#[tokio::test]
async fn report_state_without_a_stored_state_returns_none() {
    let f = Fixture::new(Kube::new(Start::Runs, vec![], 0)).await;
    let stored = f
        .service
        .report_state(&report(RunState::Completed, None))
        .await
        .expect("204");
    assert_eq!(stored, None, "204: no stored state");

    for answer in [json!({"state": "running"}), json!({"other": 1})] {
        f.ingest.lock().unwrap().state_answer = Some(answer.clone());
        let stored = f
            .service
            .report_state(&report(RunState::Completed, None))
            .await
            .expect("200 is accepted");
        assert_eq!(stored, None, "{answer}");
    }
}
