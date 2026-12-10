//! `executeInSandbox` and `reportState` (T054; contract: contracts/internal-contracts.md
//! sections 1, 2 and 4; research R5, R14). The interface is fixed by
//! `tests/integration/execute_in_sandbox.rs` (T046).
//!
//! `executeInSandbox`:
//! - First attempt (`after_seq == 0`): create the pod `run-<runId>` from
//!   [`build_pod`](crate::sandbox::pod::build_pod). If it exists (`409`), reattach to it. There is
//!   never a prompt Secret: the prompt is a literal env var of the pod (R14).
//! - Retry with output forwarded before (`after_seq > 0`): reattach only. If the pod is gone, a
//!   new pod would print a different answer, so the activity fails without a retry.
//! - Wait until the pod runs (poll `GET pods/{name}`; RBAC has no `watch`). If it does not run
//!   within `pod_start_timeout`: fail, non-retryable, and name the Kubernetes reason.
//! - Follow `GET pods/{name}/log?follow=true&container=runner`. Parse the runner JSON lines and
//!   forward chunks with `seq > after_seq` in batches to `POST /internal/v1/runs/{id}/chunks`
//!   (`Authorization: Bearer`, `X-Owner-Id`). A broken log stream is followed again; replayed
//!   chunks are skipped by `seq`.
//! - Heartbeat the last forwarded `seq` after each batch and at least every
//!   `heartbeat_interval`, also while the pod starts or the runner is silent (rate limit wait).
//! - `done` → [`ExecuteEnd::Done`]. `error` → non-retryable failure with the runner's reason. The
//!   final state is reported by the workflow through `reportState`, not here.
//! - Ingest `409` on a chunk batch (the run already has a final state in control-api, e.g. a stop
//!   stored `stopped` before the cancel arrived) → [`ExecuteEnd::RunEnded`]: forwarding ends, an
//!   info log. Not a failure (T124).
//!
//! Pod deletion (T159): `executeInSandbox` never deletes the pod. Only `RunWorkflow` deletes it,
//! through `deleteSandboxPod` ([`SandboxService::delete_sandbox_pod`]), once after
//! `executeInSandbox`, whatever its outcome (T118). Two attempts of one run can be live at once:
//! an attempt on a worker that lost the server goes on, while the server times it out and the
//! retry follows the same pod (T153). If the old attempt reaches `done` first and deleted the
//! pod, the retry would fail the run with all output delivered. Pod lifetime (SC-008): the pod
//! lives until the workflow's `deleteSandboxPod` runs, a few seconds after the runner ends.
//!
//! Cancellation (T063, `stop`): [`SandboxService::execute_or_cancel`] races `execute` against the
//! activity's cancellation. On cancel it drops the follow (no further chunk is forwarded; an
//! unsent batch is discarded) and returns [`ExecuteEnd::Cancelled`]. The workflow waits for this
//! before it reports `stopped`.
//!
//! A cancel never deletes the pod (T153). SDK 1.4.0 does not tell the activity why it was
//! cancelled. A cancel is not always a stop, e.g. the local heartbeat timeout of a worker that
//! lost the server; the retry on another worker may already follow the same pod. After a stop,
//! `RunWorkflow` deletes the pod through `deleteSandboxPod`.
//!
//! Worker shutdown (T154): the worker waits for a running attempt at most
//! `AGENT_RUNTIME_SHUTDOWN_GRACE_SECONDS`, then the SDK cancels it with the reason "worker
//! shutdown". The activity ends as on every cancel: forwarding stops, the pod stays. The SDK
//! reports a cancel for a worker shutdown as a retryable failure (type `WorkerShutdown`), with the
//! last heartbeat `lastSeq`. The server starts the retry at once, without the heartbeat timeout;
//! the retry reattaches to the pod and continues after `lastSeq`. A worker shutdown is a worker
//! loss: it does not use the budget of sandbox errors (T158, `ExecuteProgress` in the parent
//! module).
//!
//! Leak rule: error messages hold fixed text, HTTP codes, Kubernetes reasons, and the runner's
//! `error` reason (readable by contract). Never the prompt, a token, a Secret name, a log line,
//! or a response body.
use std::fmt;
use std::time::Duration;

use futures::AsyncBufReadExt;
use k8s_openapi::api::core::v1::Pod;
use kube::api::{DeleteParams, LogParams, PostParams};
use kube::{Api, Client};
use serde::{Deserialize, Serialize};
use tokio::sync::mpsc;
use tokio::time::Instant;
use tracing::Instrument;

use super::metrics::{ActivityMetrics, Outcome, SandboxEvent};
use super::{
    DELETE_SANDBOX_POD, EXECUTE_IN_SANDBOX, ExecuteInSandboxInput, REPORT_STATE, ReportStateInput,
};
use crate::sandbox::pod::{PodRequest, SandboxConfig, build_pod, pod_name};
use crate::workflows::run::RunOutcome;

/// Required: base URL of the control-api ingest API, e.g. `http://control-api:8081`
/// (its own port, apart from the public API; T190).
pub const ENV_INGEST_URL: &str = "AGENT_RUNTIME_INGEST_URL";
/// Required: path of the mounted file that holds the ingest credential. The value is never in an
/// environment variable.
pub const ENV_INGEST_TOKEN_FILE: &str = "AGENT_RUNTIME_INGEST_TOKEN_FILE";
/// Optional tuning values. They are neither hosts nor names, so they may default.
pub const ENV_POD_START_TIMEOUT_SECONDS: &str = "AGENT_RUNTIME_POD_START_TIMEOUT_SECONDS";
pub const ENV_POD_POLL_INTERVAL_MS: &str = "AGENT_RUNTIME_POD_POLL_INTERVAL_MS";
pub const ENV_BATCH_MAX_CHUNKS: &str = "AGENT_RUNTIME_BATCH_MAX_CHUNKS";
pub const ENV_BATCH_MAX_DELAY_MS: &str = "AGENT_RUNTIME_BATCH_MAX_DELAY_MS";
pub const ENV_HEARTBEAT_INTERVAL_SECONDS: &str = "AGENT_RUNTIME_HEARTBEAT_INTERVAL_SECONDS";

/// INITIAL values (no spec source): image pull and kata VM start fit in 2 min.
const DEFAULT_POD_START_TIMEOUT: Duration = Duration::from_secs(120);
const DEFAULT_POD_POLL_INTERVAL: Duration = Duration::from_secs(1);
const DEFAULT_BATCH_MAX_CHUNKS: usize = 32;
const DEFAULT_BATCH_MAX_DELAY: Duration = Duration::from_millis(200);
const DEFAULT_HEARTBEAT_INTERVAL: Duration = Duration::from_secs(10);
/// The heartbeat interval must stay below the activity heartbeat timeout (30 s).
const MAX_HEARTBEAT_INTERVAL: Duration = Duration::from_secs(20);

/// Timeout of one ingest call. Below the 30 s `reportState` limit, so the activity can retry.
const INGEST_TIMEOUT: Duration = Duration::from_secs(10);
const CONTAINER_NAME: &str = "runner";
const MAX_RUN_ID_LEN: usize = 200;

/// Settings of `executeInSandbox` and `reportState` beyond the pod spec. No defaults for hosts.
/// `Debug` hides the ingest credential.
#[derive(Clone)]
pub struct ExecuteConfig {
    /// Base URL of the control-api ingest API, e.g. `http://control-api:8081`.
    pub ingest_url: String,
    /// Service credential of the ingest API (`Authorization: Bearer <value>`).
    pub ingest_token: String,
    /// The pod must reach `Running` within this time, else the sandbox "cannot start".
    pub pod_start_timeout: Duration,
    /// Interval between two `GET pods/{name}` while waiting for the pod.
    pub pod_poll_interval: Duration,
    /// A batch is sent when it holds this many chunks ...
    pub batch_max_chunks: usize,
    /// ... or when its oldest chunk waited this long.
    pub batch_max_delay: Duration,
    /// Longest time between two heartbeats, also while the runner prints nothing.
    pub heartbeat_interval: Duration,
}

impl fmt::Debug for ExecuteConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ExecuteConfig")
            .field("ingest_url", &self.ingest_url)
            .field("ingest_token", &"[REDACTED]")
            .field("pod_start_timeout", &self.pod_start_timeout)
            .field("pod_poll_interval", &self.pod_poll_interval)
            .field("batch_max_chunks", &self.batch_max_chunks)
            .field("batch_max_delay", &self.batch_max_delay)
            .field("heartbeat_interval", &self.heartbeat_interval)
            .finish()
    }
}

/// Configuration error: variable names and fixed reasons only, never values.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct ExecuteConfigError {
    pub missing: Vec<String>,
    pub invalid: Vec<String>,
}

impl fmt::Display for ExecuteConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut parts = Vec::new();
        if !self.missing.is_empty() {
            parts.push(format!(
                "missing required environment variables: {}",
                self.missing.join(", ")
            ));
        }
        parts.extend(self.invalid.iter().cloned());
        f.write_str(&parts.join("; "))
    }
}

impl std::error::Error for ExecuteConfigError {}

impl ExecuteConfig {
    /// Reads the process environment and the credential file.
    pub fn from_env() -> Result<Self, ExecuteConfigError> {
        Self::from_lookup(
            |name| std::env::var(name).ok(),
            |path| std::fs::read_to_string(path),
        )
    }

    /// Same as [`from_env`](Self::from_env) with an injected lookup and file reader (tests).
    pub fn from_lookup(
        lookup: impl Fn(&str) -> Option<String>,
        read_file: impl Fn(&str) -> std::io::Result<String>,
    ) -> Result<Self, ExecuteConfigError> {
        let get = |name: &str| {
            lookup(name)
                .map(|v| v.trim().to_owned())
                .filter(|v| !v.is_empty())
        };
        let mut error = ExecuteConfigError::default();
        let ingest_url = get(ENV_INGEST_URL);
        let token_file = get(ENV_INGEST_TOKEN_FILE);
        for (name, value) in [
            (ENV_INGEST_URL, &ingest_url),
            (ENV_INGEST_TOKEN_FILE, &token_file),
        ] {
            if value.is_none() {
                error.missing.push(name.to_owned());
            }
        }
        if let Some(url) = &ingest_url
            && !reqwest::Url::parse(url).is_ok_and(|u| matches!(u.scheme(), "http" | "https"))
        {
            error
                .invalid
                .push(format!("{ENV_INGEST_URL} is not an http(s) URL"));
        }
        let ingest_token = token_file.as_deref().and_then(|path| {
            match read_file(path).map(|t| t.trim().to_owned()) {
                Ok(token) if !token.is_empty() => Some(token),
                Ok(_) => {
                    error.invalid.push(format!(
                        "the file named by {ENV_INGEST_TOKEN_FILE} is empty"
                    ));
                    None
                }
                Err(_) => {
                    error.invalid.push(format!(
                        "the file named by {ENV_INGEST_TOKEN_FILE} cannot be read"
                    ));
                    None
                }
            }
        });
        let mut number = |name: &str, default: u64, min: u64, max: u64| match get(name) {
            None => default,
            Some(v) => match v.parse::<u64>() {
                Ok(n) if (min..=max).contains(&n) => n,
                _ => {
                    error
                        .invalid
                        .push(format!("{name} must be a whole number from {min} to {max}"));
                    default
                }
            },
        };
        let pod_start_timeout = Duration::from_secs(number(
            ENV_POD_START_TIMEOUT_SECONDS,
            DEFAULT_POD_START_TIMEOUT.as_secs(),
            1,
            3600,
        ));
        let pod_poll_interval = Duration::from_millis(number(
            ENV_POD_POLL_INTERVAL_MS,
            DEFAULT_POD_POLL_INTERVAL.as_millis() as u64,
            10,
            60_000,
        ));
        let batch_max_chunks = number(
            ENV_BATCH_MAX_CHUNKS,
            DEFAULT_BATCH_MAX_CHUNKS as u64,
            1,
            10_000,
        ) as usize;
        let batch_max_delay = Duration::from_millis(number(
            ENV_BATCH_MAX_DELAY_MS,
            DEFAULT_BATCH_MAX_DELAY.as_millis() as u64,
            1,
            10_000,
        ));
        let heartbeat_interval = Duration::from_secs(number(
            ENV_HEARTBEAT_INTERVAL_SECONDS,
            DEFAULT_HEARTBEAT_INTERVAL.as_secs(),
            1,
            MAX_HEARTBEAT_INTERVAL.as_secs(),
        ));
        match (ingest_url, ingest_token) {
            (Some(ingest_url), Some(ingest_token))
                if error.missing.is_empty() && error.invalid.is_empty() =>
            {
                Ok(Self {
                    ingest_url: ingest_url.trim_end_matches('/').to_owned(),
                    ingest_token,
                    pod_start_timeout,
                    pod_poll_interval,
                    batch_max_chunks,
                    batch_max_delay,
                    heartbeat_interval,
                })
            }
            _ => Err(error),
        }
    }
}

/// Failure of `executeInSandbox` or `reportState`: readable, never holds a token, a credential,
/// or the prompt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SandboxError {
    pub retryable: bool,
    pub message: String,
    /// control-api answered `409` to chunks: the run has a final state there (T124).
    /// [`SandboxService::execute`] turns this into [`ExecuteEnd::RunEnded`].
    run_ended: bool,
}

impl fmt::Display for SandboxError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for SandboxError {}

impl SandboxError {
    fn retryable(message: impl Into<String>) -> Self {
        Self {
            retryable: true,
            message: message.into(),
            run_ended: false,
        }
    }

    fn fatal(message: impl Into<String>) -> Self {
        Self {
            retryable: false,
            message: message.into(),
            run_ended: false,
        }
    }

    fn run_ended(what: &str) -> Self {
        Self {
            run_ended: true,
            ..Self::fatal(format!(
                "control-api did not accept the run {what}: the run has already ended (HTTP 409)"
            ))
        }
    }

    /// The same error, non-retryable: the last retryable sandbox error of the budget (T158).
    pub fn into_final(self) -> Self {
        Self {
            retryable: false,
            ..self
        }
    }

    /// Temporal failure: retryable or non-retryable, with the readable message.
    pub fn into_activity_error(self) -> temporalio_sdk::activities::ActivityError {
        let failure = if self.retryable {
            temporalio_sdk::ApplicationFailure::new(self.message)
        } else {
            temporalio_sdk::ApplicationFailure::non_retryable(self.message)
        };
        temporalio_sdk::activities::ActivityError::application(failure)
    }
}

/// One line of the runner output (contract section 4).
#[derive(Debug, Deserialize, PartialEq, Eq)]
#[serde(tag = "type", rename_all = "lowercase")]
enum RunnerLine {
    Chunk { seq: u32, text: String },
    Done,
    Error { reason: String },
}

/// Body of `POST .../chunks`.
#[derive(Serialize)]
struct ChunksBody<'a> {
    items: &'a [ChunkItem],
}

#[derive(Debug, Clone, Serialize)]
struct ChunkItem {
    seq: u32,
    text: String,
}

/// Body of `POST .../state`.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct StateBody<'a> {
    state: crate::workflows::run::RunState,
    #[serde(skip_serializing_if = "Option::is_none")]
    failure_reason: Option<&'a str>,
}

/// Client of the control-api ingest API. `Debug` hides the credential.
#[derive(Clone)]
struct IngestClient {
    http: reqwest::Client,
    base_url: String,
    token: String,
}

impl IngestClient {
    fn new(base_url: &str, token: &str) -> Result<Self, reqwest::Error> {
        let http = reqwest::Client::builder()
            .timeout(INGEST_TIMEOUT)
            .redirect(reqwest::redirect::Policy::none())
            .build()?;
        Ok(Self {
            http,
            base_url: base_url.trim_end_matches('/').to_owned(),
            token: token.to_owned(),
        })
    }

    /// `POST /internal/v1/runs/{id}/{what}`. `run_id` is checked by the caller. Returns the
    /// success response; its body is read only by `state`.
    async fn post(
        &self,
        run_id: &str,
        owner_id: &str,
        what: &str,
        body: &impl Serialize,
    ) -> Result<reqwest::Response, SandboxError> {
        let url = format!("{}/internal/v1/runs/{run_id}/{what}", self.base_url);
        let response = self
            .http
            .post(url)
            .bearer_auth(&self.token)
            .header("X-Owner-Id", owner_id)
            .json(body)
            .send()
            .await
            // No `Display` of the error: it can carry the URL. A fixed text is enough.
            .map_err(|e| {
                if e.is_timeout() {
                    SandboxError::retryable("control-api did not answer in time")
                } else {
                    SandboxError::retryable("control-api is not reachable")
                }
            })?;
        let status = response.status();
        if status.is_success() {
            return Ok(response);
        }
        let code = status.as_u16();
        Err(match code {
            409 => SandboxError::run_ended(what),
            408 | 425 | 429 | 500..=599 => SandboxError::retryable(format!(
                "control-api is not available for the run {what} (HTTP {code})"
            )),
            _ => SandboxError::fatal(format!("control-api rejected the run {what} (HTTP {code})")),
        })
    }
}

/// What `GET pods/{name}` says about the runner.
#[derive(Debug, Clone, PartialEq, Eq)]
enum PodStatus {
    /// Not running yet. `reason`: the container's waiting reason, if any (e.g. `ErrImagePull`).
    Pending {
        reason: Option<String>,
    },
    Running,
    /// The runner process ended.
    Terminated {
        exit_code: Option<i32>,
    },
}

fn pod_status(pod: &Pod) -> PodStatus {
    let status = pod.status.as_ref();
    let container = status
        .and_then(|s| s.container_statuses.as_ref())
        .and_then(|cs| cs.iter().find(|c| c.name == CONTAINER_NAME));
    let state = container.and_then(|c| c.state.as_ref());
    if let Some(t) = state.and_then(|s| s.terminated.as_ref()) {
        return PodStatus::Terminated {
            exit_code: Some(t.exit_code),
        };
    }
    match status.and_then(|s| s.phase.as_deref()) {
        Some("Running") => PodStatus::Running,
        Some("Succeeded" | "Failed") => PodStatus::Terminated { exit_code: None },
        _ => PodStatus::Pending {
            reason: state
                .and_then(|s| s.waiting.as_ref())
                .and_then(|w| w.reason.clone()),
        },
    }
}

/// Kubernetes reasons are short CamelCase words. Anything else is not shown.
fn safe_reason(reason: &str) -> Option<&str> {
    (!reason.is_empty() && reason.len() <= 64 && reason.bytes().all(|b| b.is_ascii_alphanumeric()))
        .then_some(reason)
}

/// Maps a pod API error. Only the HTTP code and the Kubernetes reason are used, never the
/// message text (it can name the image or the Secret).
fn pod_api_error(e: &kube::Error, what: &str) -> SandboxError {
    match e {
        kube::Error::Api(status) => {
            let code = status.code;
            let reason = safe_reason(&status.reason)
                .map(|r| format!(", {r}"))
                .unwrap_or_default();
            match code {
                409 | 429 | 500..=599 => SandboxError::retryable(format!(
                    "kubernetes {what} failed, retry (HTTP {code}{reason})"
                )),
                _ => SandboxError::fatal(format!(
                    "kubernetes rejected the {what} (HTTP {code}{reason})"
                )),
            }
        }
        _ => SandboxError::retryable(format!("kubernetes {what} failed, retry (transport)")),
    }
}

fn api_code(e: &kube::Error) -> Option<u16> {
    match e {
        kube::Error::Api(s) => Some(s.code),
        _ => None,
    }
}

/// The run id becomes a pod name and a URL path segment: lowercase letters, digits and `-`.
fn check_run_id(run_id: &str) -> Result<(), SandboxError> {
    let ok = !run_id.is_empty()
        && run_id.len() <= MAX_RUN_ID_LEN
        && run_id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && !run_id.starts_with('-')
        && !run_id.ends_with('-');
    if ok {
        Ok(())
    } else {
        Err(SandboxError::fatal(
            "run id is not valid for a pod name (lowercase letters, digits and '-' only)",
        ))
    }
}

/// Calls `heartbeat` at most once per interval, unless forced.
struct Beat<'a> {
    heartbeat: &'a (dyn Fn(u32) + Send + Sync),
    interval: Duration,
    last: Option<Instant>,
}

impl Beat<'_> {
    fn now(&mut self, seq: u32) {
        (self.heartbeat)(seq);
        self.last = Some(Instant::now());
    }

    fn due(&mut self, seq: u32) {
        if self.last.is_none_or(|at| at.elapsed() >= self.interval) {
            self.now(seq);
        }
    }
}

/// Aborts the log reader task when the follow ends.
struct AbortOnDrop(tokio::task::JoinHandle<()>);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// How one log stream ended.
enum StreamEnd {
    /// The runner printed `done`.
    Done,
    /// The stream ended (or broke) before `done` or `error`.
    Closed,
}

/// How `executeInSandbox` ended without an error.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExecuteEnd {
    /// The runner printed `done`.
    Done,
    /// The activity was cancelled (a `stop`, a timeout, or a worker shutdown): forwarding has
    /// stopped. The pod stays (T153).
    Cancelled,
    /// control-api answered `409` to a chunk batch: the run already has a final state there
    /// (e.g. a stop stored `stopped` before the cancel reached the activity). Forwarding ends;
    /// the workflow deletes the pod. Not a failure (T124).
    RunEnded,
}

/// State of `executeInSandbox` and `reportState`: the pod API of the sandbox namespace and the
/// ingest client.
pub struct SandboxService {
    sandbox: SandboxConfig,
    execute: ExecuteConfig,
    pods: Api<Pod>,
    ingest: IngestClient,
    metrics: ActivityMetrics,
}

impl SandboxService {
    pub fn new(
        sandbox: SandboxConfig,
        execute: ExecuteConfig,
        kube: Client,
    ) -> Result<Self, reqwest::Error> {
        Self::with_metrics(sandbox, execute, kube, ActivityMetrics::global())
    }

    /// Like [`new`](Self::new), with the meter that receives the metrics (tests, T157).
    pub fn with_meter(
        sandbox: SandboxConfig,
        execute: ExecuteConfig,
        kube: Client,
        meter: &telemetry::RedactingMeter,
    ) -> Result<Self, reqwest::Error> {
        Self::with_metrics(sandbox, execute, kube, ActivityMetrics::new(meter))
    }

    fn with_metrics(
        sandbox: SandboxConfig,
        execute: ExecuteConfig,
        kube: Client,
        metrics: ActivityMetrics,
    ) -> Result<Self, reqwest::Error> {
        let ingest = IngestClient::new(&execute.ingest_url, &execute.ingest_token)?;
        Ok(Self {
            pods: Api::namespaced(kube, &sandbox.namespace),
            sandbox,
            execute,
            ingest,
            metrics,
        })
    }

    /// `reportState`: `POST /internal/v1/runs/{id}/state`. Idempotent at control-api: a final
    /// state is written once, later calls change nothing.
    ///
    /// Returns the final state that control-api holds (T125): the `200` answer body. It differs
    /// from the reported state if the run ended there first, e.g. a stop stored `stopped` after
    /// `executeInSandbox` ended. `None` if the answer carries no final state (an older
    /// control-api answers `204`): the reported state stands.
    pub async fn report_state(
        &self,
        input: &ReportStateInput,
    ) -> Result<Option<RunOutcome>, SandboxError> {
        let started = std::time::Instant::now();
        let result = self
            .report_state_inner(input)
            .instrument(telemetry::run_span(&input.run_id))
            .await;
        let outcome = Outcome::of(&result, |e| e.retryable);
        self.metrics.record(REPORT_STATE, outcome, started);
        result
    }

    async fn report_state_inner(
        &self,
        input: &ReportStateInput,
    ) -> Result<Option<RunOutcome>, SandboxError> {
        check_run_id(&input.run_id)?;
        let body = StateBody {
            state: input.state,
            failure_reason: input.failure_reason.as_deref(),
        };
        let response = self
            .ingest
            .post(&input.run_id, &input.owner_id, "state", &body)
            .await?;
        // A broken or empty body is not an error: the state is stored; only the answer is lost.
        let stored = match response.bytes().await {
            Ok(bytes) if !bytes.is_empty() => serde_json::from_slice::<RunOutcome>(&bytes)
                .ok()
                .filter(|o| o.state != crate::workflows::run::RunState::Running),
            _ => None,
        };
        // T185: the readable failure reason of the run, redacted (FR-016, constitution VII). An
        // absent reason records no field.
        let failure_reason = input.failure_reason.as_deref().map(telemetry::redact);
        let failure_reason = failure_reason.as_deref();
        match &stored {
            Some(s) if s.state != input.state => tracing::info!(
                run_id = %input.run_id,
                reported = ?input.state,
                stored = ?s.state,
                failure_reason,
                "run state reported; control-api holds another final state"
            ),
            _ => tracing::info!(
                run_id = %input.run_id,
                state = ?input.state,
                failure_reason,
                "run state reported"
            ),
        }
        Ok(stored)
    }

    /// Runs the sandbox for one run until the runner prints `done` or `error`, or control-api
    /// answers `409` to a chunk batch ([`ExecuteEnd::RunEnded`]).
    /// `after_seq` is the last forwarded `seq` from the heartbeat details of an earlier attempt
    /// (0 on the first attempt).
    pub async fn execute(
        &self,
        input: &ExecuteInSandboxInput,
        after_seq: u32,
        heartbeat: &(dyn Fn(u32) + Send + Sync),
    ) -> Result<ExecuteEnd, SandboxError> {
        let result = self
            .execute_inner(input, after_seq, heartbeat)
            .instrument(telemetry::run_span(&input.run_id))
            .await;
        // The pod stays in every case: only `deleteSandboxPod` deletes it (T159).
        match result {
            Ok(()) => Ok(ExecuteEnd::Done),
            // T124: the run already has a final state in control-api (normally a stop that was
            // stored before the cancel reached this activity). Forwarding ends here.
            Err(e) if e.run_ended => {
                self.metrics.event(SandboxEvent::RunEnded);
                tracing::info!(
                    run_id = %input.run_id,
                    "the run has ended in control-api: forwarding stopped"
                );
                Ok(ExecuteEnd::RunEnded)
            }
            Err(e) => Err(e),
        }
    }

    /// [`execute`](Self::execute) until `cancelled` resolves. On cancel: stop forwarding, keep the
    /// pod, and return [`ExecuteEnd::Cancelled`]. If the run ends first, its result is returned.
    ///
    /// The pod stays because a cancel is not always a stop (T153). After a stop, `RunWorkflow`
    /// deletes the pod through `deleteSandboxPod`.
    pub async fn execute_or_cancel(
        &self,
        input: &ExecuteInSandboxInput,
        after_seq: u32,
        heartbeat: &(dyn Fn(u32) + Send + Sync),
        cancelled: impl std::future::Future<Output = ()>,
    ) -> Result<ExecuteEnd, SandboxError> {
        let started = std::time::Instant::now();
        let result = tokio::select! {
            // Biased: a cancel that is already there wins, so nothing more is forwarded.
            biased;
            () = cancelled => {
                // Dropping the `execute` future ends the log follow and any batch not yet sent.
                tracing::info!(run_id = %input.run_id, "run cancelled: forwarding stopped, the sandbox pod stays");
                self.metrics.event(SandboxEvent::Cancelled);
                Ok(ExecuteEnd::Cancelled)
            }
            result = self.execute(input, after_seq, heartbeat) => result,
        };
        let outcome = match &result {
            Ok(ExecuteEnd::Cancelled) => Outcome::Cancelled,
            other => Outcome::of(other, |e| e.retryable),
        };
        self.metrics.record(EXECUTE_IN_SANDBOX, outcome, started);
        result
    }

    async fn execute_inner(
        &self,
        input: &ExecuteInSandboxInput,
        after_seq: u32,
        heartbeat: &(dyn Fn(u32) + Send + Sync),
    ) -> Result<(), SandboxError> {
        check_run_id(&input.run_id)?;
        let name = pod_name(&input.run_id);
        let mut beat = Beat {
            heartbeat,
            interval: self.execute.heartbeat_interval,
            last: None,
        };
        beat.now(after_seq);
        self.create_or_reattach(input, &name, after_seq).await?;
        self.wait_until_started(&name, after_seq, &mut beat).await?;
        self.follow(input, &name, after_seq, &mut beat).await
    }

    /// `deleteSandboxPod`: deletes the pod `run-<runId>`. Idempotent: `404` (no pod) is success.
    /// `409`, `429` and `5xx` are retryable; other API errors are not.
    pub async fn delete_sandbox_pod(&self, run_id: &str) -> Result<(), SandboxError> {
        let started = std::time::Instant::now();
        let result = self
            .delete_pod_inner(run_id)
            .instrument(telemetry::run_span(run_id))
            .await;
        let outcome = Outcome::of(&result, |e| e.retryable);
        self.metrics.record(DELETE_SANDBOX_POD, outcome, started);
        result
    }

    async fn delete_pod_inner(&self, run_id: &str) -> Result<(), SandboxError> {
        check_run_id(run_id)?;
        let name = pod_name(run_id);
        match self.pods.delete(&name, &DeleteParams::default()).await {
            Ok(_) => {
                tracing::info!(run_id, "sandbox pod deleted");
                Ok(())
            }
            Err(e) if api_code(&e) == Some(404) => Ok(()),
            Err(e) => Err(pod_api_error(&e, "pod delete")),
        }
    }

    async fn create_or_reattach(
        &self,
        input: &ExecuteInSandboxInput,
        name: &str,
        after_seq: u32,
    ) -> Result<(), SandboxError> {
        if after_seq > 0 {
            // Output was forwarded before: only the same pod can continue it.
            return match self.pods.get(name).await {
                Ok(_) => {
                    self.metrics.event(SandboxEvent::PodReattached);
                    tracing::info!(run_id = %input.run_id, after_seq, "reattached to the sandbox pod");
                    Ok(())
                }
                Err(e) if api_code(&e) == Some(404) => Err(SandboxError::fatal(
                    "the sandbox was removed before the run ended; the output cannot continue",
                )),
                Err(e) => Err(pod_api_error(&e, "pod read")),
            };
        }
        let pod = build_pod(
            &self.sandbox,
            &PodRequest {
                run_id: input.run_id.clone(),
                token_secret_name: input.secret_name.clone(),
                prompt: input.prompt.clone(),
            },
        );
        match self.pods.create(&PostParams::default(), &pod).await {
            Ok(_) => {
                self.metrics.event(SandboxEvent::PodCreated);
                tracing::info!(run_id = %input.run_id, "sandbox pod created");
                Ok(())
            }
            Err(e) if api_code(&e) == Some(409) => {
                self.metrics.event(SandboxEvent::PodReattached);
                tracing::info!(run_id = %input.run_id, "sandbox pod exists: reattached");
                Ok(())
            }
            Err(e) => {
                let detail = pod_api_error(&e, "pod create");
                if detail.retryable {
                    Err(detail)
                } else {
                    Err(SandboxError::fatal(format!(
                        "the sandbox could not start: {}",
                        detail.message
                    )))
                }
            }
        }
    }

    /// Polls the pod until the runner runs or has ended.
    async fn wait_until_started(
        &self,
        name: &str,
        seq: u32,
        beat: &mut Beat<'_>,
    ) -> Result<(), SandboxError> {
        let deadline = Instant::now() + self.execute.pod_start_timeout;
        let mut last_reason: Option<String> = None;
        loop {
            match self.pods.get(name).await {
                Ok(pod) => match pod_status(&pod) {
                    PodStatus::Running | PodStatus::Terminated { .. } => return Ok(()),
                    PodStatus::Pending { reason } => {
                        if reason.is_some() {
                            last_reason = reason;
                        }
                    }
                },
                Err(e) if api_code(&e) == Some(404) => {
                    return Err(SandboxError::retryable(
                        "the sandbox pod disappeared while it was starting",
                    ));
                }
                Err(e) => return Err(pod_api_error(&e, "pod read")),
            }
            if Instant::now() >= deadline {
                let reason = last_reason
                    .as_deref()
                    .and_then(safe_reason)
                    .map(|r| format!(" (container waiting: {r})"))
                    .unwrap_or_else(|| " (pod pending)".to_owned());
                return Err(SandboxError::fatal(format!(
                    "the sandbox did not start within {} s{reason}",
                    self.execute.pod_start_timeout.as_secs_f32()
                )));
            }
            beat.due(seq);
            let wait = self
                .execute
                .pod_poll_interval
                .min(deadline.saturating_duration_since(Instant::now()));
            tokio::time::sleep(wait).await;
        }
    }

    /// Follows the runner log until `done` or `error`. A broken stream is followed again.
    async fn follow(
        &self,
        input: &ExecuteInSandboxInput,
        name: &str,
        after_seq: u32,
        beat: &mut Beat<'_>,
    ) -> Result<(), SandboxError> {
        let mut last = after_seq;
        // Set once the pod has ended: the next stream is the complete log, and the last chance.
        let mut ended = false;
        loop {
            let params = LogParams {
                follow: true,
                container: Some(CONTAINER_NAME.to_owned()),
                ..LogParams::default()
            };
            match self.pods.log_stream(name, &params).await {
                Ok(reader) => {
                    if let StreamEnd::Done = self.pump(reader, input, &mut last, beat).await? {
                        tracing::info!(run_id = %input.run_id, last_seq = last, "runner done");
                        return Ok(());
                    }
                }
                // 400: the container is not ready for logs yet; transport or 5xx: try again.
                Err(e) if matches!(api_code(&e), None | Some(400 | 429 | 500..=599)) => {}
                Err(e) => return Err(pod_api_error(&e, "log read")),
            }
            if ended {
                return Err(SandboxError::fatal(
                    "the sandbox runner ended without a result",
                ));
            }
            match self.pods.get(name).await {
                Ok(pod) => {
                    if let PodStatus::Terminated { exit_code } = pod_status(&pod) {
                        ended = true;
                        if let Some(code) = exit_code {
                            tracing::warn!(run_id = %input.run_id, exit_code = code, "runner ended; reading its log once more");
                        }
                    }
                }
                Err(e) if api_code(&e) == Some(404) => {
                    return Err(SandboxError::fatal(
                        "the sandbox was removed before the run ended",
                    ));
                }
                Err(e) => return Err(pod_api_error(&e, "pod read")),
            }
            beat.due(last);
            if !ended {
                tokio::time::sleep(self.execute.pod_poll_interval).await;
            }
        }
    }

    /// Reads one log stream: forwards chunks in batches, heartbeats, and stops at `done`,
    /// `error`, or the end of the stream. `last` is the last forwarded `seq`.
    async fn pump(
        &self,
        reader: impl futures::AsyncBufRead + Send + 'static,
        input: &ExecuteInSandboxInput,
        last: &mut u32,
        beat: &mut Beat<'_>,
    ) -> Result<StreamEnd, SandboxError> {
        // A reader task keeps line reads out of `select!` (a cancelled read would lose bytes).
        let (tx, mut lines) = mpsc::channel::<Vec<u8>>(64);
        let _reader = AbortOnDrop(tokio::spawn(async move {
            let mut reader = Box::pin(reader);
            loop {
                let mut line = Vec::new();
                match reader.read_until(b'\n', &mut line).await {
                    Ok(0) | Err(_) => return,
                    Ok(_) => {
                        if tx.send(line).await.is_err() {
                            return;
                        }
                    }
                }
            }
        }));

        let mut batch: Vec<ChunkItem> = Vec::new();
        let mut batch_due: Option<Instant> = None;
        let mut ticker = tokio::time::interval(self.execute.heartbeat_interval);
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            let flush_at = batch_due.unwrap_or_else(|| Instant::now() + Duration::from_secs(3600));
            tokio::select! {
                line = lines.recv() => {
                    let Some(line) = line else {
                        self.flush(input, &mut batch, last, beat).await?;
                        return Ok(StreamEnd::Closed);
                    };
                    match serde_json::from_slice::<RunnerLine>(&line) {
                        Ok(RunnerLine::Chunk { seq, text }) => {
                            let newest = batch.last().map_or(*last, |c| c.seq);
                            if seq > newest {
                                batch.push(ChunkItem { seq, text });
                                batch_due.get_or_insert_with(|| Instant::now() + self.execute.batch_max_delay);
                            }
                            if batch.len() >= self.execute.batch_max_chunks {
                                self.flush(input, &mut batch, last, beat).await?;
                                batch_due = None;
                            }
                        }
                        Ok(RunnerLine::Done) => {
                            self.flush(input, &mut batch, last, beat).await?;
                            self.metrics.event(SandboxEvent::RunnerDone);
                            return Ok(StreamEnd::Done);
                        }
                        Ok(RunnerLine::Error { reason }) => {
                            self.flush(input, &mut batch, last, beat).await?;
                            self.metrics.event(SandboxEvent::RunnerError);
                            // T185: the readable reason, redacted (FR-016, constitution VII).
                            tracing::warn!(
                                run_id = %input.run_id,
                                reason = %telemetry::redact(&reason),
                                "runner reported an error"
                            );
                            return Err(SandboxError::fatal(reason));
                        }
                        // Not a runner event (e.g. a stderr line). Never logged: it can hold data.
                        Err(_) => tracing::debug!(run_id = %input.run_id, "skipped a log line that is not a runner event"),
                    }
                }
                _ = tokio::time::sleep_until(flush_at), if batch_due.is_some() => {
                    self.flush(input, &mut batch, last, beat).await?;
                    batch_due = None;
                }
                _ = ticker.tick() => beat.due(*last),
            }
        }
    }

    /// Sends the batch, then heartbeats the new last `seq`.
    async fn flush(
        &self,
        input: &ExecuteInSandboxInput,
        batch: &mut Vec<ChunkItem>,
        last: &mut u32,
        beat: &mut Beat<'_>,
    ) -> Result<(), SandboxError> {
        let Some(newest) = batch.last().map(|c| c.seq) else {
            return Ok(());
        };
        self.ingest
            .post(
                &input.run_id,
                &input.owner_id,
                "chunks",
                &ChunksBody { items: batch },
            )
            .await?;
        self.metrics.chunks_forwarded(batch.len());
        batch.clear();
        *last = newest;
        beat.now(newest);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[test]
    fn runner_lines_parse() {
        let parse = |s: &str| serde_json::from_str::<RunnerLine>(s).ok();
        assert_eq!(
            parse(r#"{"type":"chunk","seq":3,"text":"hi"}"#),
            Some(RunnerLine::Chunk {
                seq: 3,
                text: "hi".into()
            })
        );
        assert_eq!(parse(r#"{"type":"done"}"#), Some(RunnerLine::Done));
        assert_eq!(
            parse(r#"{"type":"error","reason":"r"}"#),
            Some(RunnerLine::Error { reason: "r".into() })
        );
        for other in [
            "",
            "plain text",
            r#"{"type":"other"}"#,
            r#"{"type":"chunk"}"#,
        ] {
            assert_eq!(parse(other), None, "{other}");
        }
    }

    #[test]
    fn run_id_must_be_a_dns_label() {
        assert!(check_run_id("0b5d6d52-6d0e-4a1f-9a55-3b1c0a0f7e11").is_ok());
        for bad in ["", "A", "a/b", "-a", "a-", "a b"] {
            assert!(check_run_id(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn only_short_reason_words_are_shown() {
        assert_eq!(safe_reason("ErrImagePull"), Some("ErrImagePull"));
        assert_eq!(safe_reason("pull of registry/x failed"), None);
        assert_eq!(safe_reason(""), None);
    }

    fn env(pairs: &[(&'static str, &str)]) -> HashMap<&'static str, String> {
        pairs.iter().map(|(k, v)| (*k, (*v).to_owned())).collect()
    }

    fn load(
        env: &HashMap<&'static str, String>,
        file: std::io::Result<String>,
    ) -> Result<ExecuteConfig, ExecuteConfigError> {
        let file = file.map_err(|e| e.kind());
        ExecuteConfig::from_lookup(
            |n| env.get(n).cloned(),
            |_| file.clone().map_err(std::io::Error::from),
        )
    }

    #[test]
    fn config_reads_the_token_from_the_file_and_defaults_the_tuning() {
        let e = env(&[
            (ENV_INGEST_URL, "http://control-api:8080/"),
            (ENV_INGEST_TOKEN_FILE, "/var/run/ingest/token"),
        ]);
        let cfg = load(&e, Ok("tok-value\n".into())).expect("valid");
        assert_eq!(cfg.ingest_url, "http://control-api:8080");
        assert_eq!(cfg.ingest_token, "tok-value");
        assert_eq!(cfg.pod_start_timeout, DEFAULT_POD_START_TIMEOUT);
        assert_eq!(cfg.heartbeat_interval, DEFAULT_HEARTBEAT_INTERVAL);
        assert!(
            !format!("{cfg:?}").contains("tok-value"),
            "Debug hides the token"
        );
    }

    #[test]
    fn config_names_problems_and_never_values() {
        let err = load(&env(&[]), Ok("t".into())).unwrap_err();
        assert_eq!(err.missing, vec![ENV_INGEST_URL, ENV_INGEST_TOKEN_FILE]);

        let e = env(&[
            (ENV_INGEST_URL, "ftp://secret-host"),
            (ENV_INGEST_TOKEN_FILE, "/x"),
            (ENV_HEARTBEAT_INTERVAL_SECONDS, "30"),
            (ENV_BATCH_MAX_CHUNKS, "0"),
        ]);
        let text = load(&e, Ok(" ".into())).unwrap_err().to_string();
        for name in [
            ENV_INGEST_URL,
            ENV_INGEST_TOKEN_FILE,
            ENV_HEARTBEAT_INTERVAL_SECONDS,
            ENV_BATCH_MAX_CHUNKS,
        ] {
            assert!(text.contains(name), "{name}: {text}");
        }
        assert!(!text.contains("secret-host"));

        let e = env(&[(ENV_INGEST_URL, "http://a"), (ENV_INGEST_TOKEN_FILE, "/x")]);
        let text = load(&e, Err(std::io::ErrorKind::NotFound.into()))
            .unwrap_err()
            .to_string();
        assert!(text.contains("cannot be read"), "{text}");
    }
}
