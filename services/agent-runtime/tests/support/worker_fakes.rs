//! Shared fakes and helpers of the worker tests (`worker_restart.rs`, T074; `worker_shutdown.rs`,
//! T154). Moved from `worker_restart.rs` without a change of behavior.
//!
//! One ephemeral port plays the Kubernetes API (Secrets and pods; a real `kube::Client` points at
//! it), the broker token API, and the control-api ingest API. The fake pod holds the runner output
//! as a printed log, as Kubernetes does: each log request returns every line printed so far, then
//! follows new lines until the runner exits. A test "prints" the runner lines.

use std::{
    convert::Infallible,
    net::SocketAddr,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use agent_runtime::{
    activities::{
        RunActivities,
        sandbox::{ExecuteConfig, SandboxService},
        token::{TokenConfig, TokenService},
    },
    sandbox::pod::{RunnerBackend, SandboxConfig},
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
use temporalio_client::{Client, WorkflowDescribeOptions};
use temporalio_sdk::testing::{EphemeralExe, EphemeralExeVersion};

pub const ENV_VAR: &str = "AGENT_RUNTIME_TEST_TEMPORAL";
pub const NS: &str = "sandbox-ns";
pub const RUN_ID: &str = "4c7e1f0a-2b3d-4e5f-8a9b-0c1d2e3f4a5b";
pub const OWNER_ID: &str = "owner-restart";
pub const PROMPT: &str = "write a long answer";
pub const INGEST_TOKEN: &str = "ingest-test-token";
pub const RUN_TOKEN: &str = "rtk_Zx1Qw8Lk3Pa9Vb2Nc7Md4Fe6Gh1Jt5Ry0UiOpAsDf";
pub const DIGEST: &str = "sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

// ---------- fakes: Kubernetes API, broker, control-api ingest ----------

/// The pod `run-<runId>` and its printed runner log.
pub struct Pod {
    pub spec: Value,
    pub printed: Vec<String>,
    pub exited: bool,
}

#[derive(Default)]
pub struct Fake {
    pub pod: Option<Pod>,
    pub secrets: Vec<String>,
    /// Kubernetes requests, e.g. `POST pods`, `GET log`.
    pub requests: Vec<String>,
    /// Chunk items of each accepted `POST .../chunks`, in arrival order.
    pub chunks: Vec<(u64, String)>,
    /// Paths of every ingest call.
    pub ingest_paths: Vec<String>,
    /// control-api answers `503` to chunks (a retryable sandbox error of `executeInSandbox`).
    pub chunks_unavailable: bool,
}

pub type Shared = Arc<Mutex<Fake>>;

pub fn status_body(code: u16, reason: &str) -> Json<Value> {
    Json(json!({
        "kind": "Status", "apiVersion": "v1", "metadata": {}, "status": "Failure",
        "message": "fake", "reason": reason, "code": code
    }))
}

pub async fn secret_create(State(s): State<Shared>, Json(body): Json<Value>) -> Response {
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

pub async fn secret_delete(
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

pub async fn pod_create(State(s): State<Shared>, Json(body): Json<Value>) -> Response {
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

pub fn container_status(state: Value) -> Value {
    json!({
        "name": "runner", "ready": true, "restartCount": 0,
        "image": format!("registry.example.test/runner@{DIGEST}"), "imageID": "",
        "state": state
    })
}

/// The pod runs as soon as it exists, until the runner exits.
pub async fn pod_get(
    State(s): State<Shared>,
    Path((_ns, name)): Path<(String, String)>,
) -> Response {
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

pub async fn pod_delete(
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
pub async fn pod_log(State(s): State<Shared>) -> Response {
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

pub async fn broker_issue() -> Response {
    (
        StatusCode::CREATED,
        Json(json!({"token": RUN_TOKEN, "expiresAt": "2030-01-01T00:00:00Z"})),
    )
        .into_response()
}

pub async fn broker_revoke() -> StatusCode {
    StatusCode::NO_CONTENT
}

/// control-api ingest: records chunk items; answers `204` (or `503` to chunks, if set).
pub async fn ingest(State(s): State<Shared>, uri: Uri, body: Bytes) -> StatusCode {
    let mut f = s.lock().unwrap();
    let path = uri.path().to_owned();
    if path.ends_with("/chunks") && f.chunks_unavailable {
        f.ingest_paths.push(path);
        return StatusCode::SERVICE_UNAVAILABLE;
    }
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

pub async fn serve(fake: Shared) -> SocketAddr {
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
    pub fn print_chunks(&mut self, seqs: std::ops::RangeInclusive<u32>) {
        let pod = self.pod.as_mut().expect("the pod exists");
        for seq in seqs {
            pod.printed
                .push(json!({"type": "chunk", "seq": seq, "text": text(seq)}).to_string());
        }
    }

    pub fn print_done(&mut self) {
        let pod = self.pod.as_mut().expect("the pod exists");
        pod.printed.push(json!({"type": "done"}).to_string());
        pod.exited = true;
    }

    pub fn count(&self, request: &str) -> usize {
        self.requests.iter().filter(|r| *r == request).count()
    }
}

pub fn text(seq: u32) -> String {
    format!("word{seq} ")
}

// ---------- workers ----------

/// The worker's activities, built on the fakes. Each worker builds its own, as a new process
/// does.
pub fn activities(fake_addr: SocketAddr) -> RunActivities {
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
        ephemeral_storage_limit: "1Gi".to_owned(),
        state_size_limit: "256Mi".to_owned(),
        active_deadline_seconds: 3900,
        anthropic_base_url: "http://broker.test:8080".to_owned(),
        model: "test-model".to_owned(),
        backend: RunnerBackend::MessagesApi,
        run_as_user: 65532,
        probe_egress_url: None,
        runner_limits: Default::default(),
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

// ---------- Temporal server and history ----------

pub fn server_executable() -> EphemeralExe {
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

pub fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

pub async fn wait_for(what: &str, limit: Duration, mut ready: impl FnMut() -> bool) {
    let deadline = Instant::now() + limit;
    while !ready() {
        assert!(Instant::now() < deadline, "timed out waiting for: {what}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// `lastSeq` in the heartbeat details that the server holds for the running `executeInSandbox`.
/// The details are `{ lastSeq, sandboxErrors }` (T158) or, before T158, a bare `lastSeq`.
pub async fn server_heartbeat<W: temporalio_common::HasWorkflowDefinition>(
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
    let details: Value = serde_json::from_slice(&payload.data).ok()?;
    let last_seq = details.get("lastSeq").unwrap_or(&details);
    last_seq.as_u64().and_then(|n| u32::try_from(n).ok())
}

/// `(attempt, identity, last failure)` of the `ActivityTaskStarted` event of `executeInSandbox`.
pub async fn execute_started<W: temporalio_common::HasWorkflowDefinition>(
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
