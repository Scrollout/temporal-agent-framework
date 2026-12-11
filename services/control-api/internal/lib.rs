//! control-api library.
//!
//! Store (T050), public API (T051–T052), ingest API (T053), configuration and Temporal
//! starter (T055), stop (T064), list (T070), invariant probe and dependency health (spec 002,
//! `invariants`, `health`). Entry point: `cmd/control-api/main.rs`.
//! Contracts: `api/v1/main.tsp` (public), `api/v1/internal.md` (ingest).

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

pub mod config;
pub mod health;
pub mod http;
pub mod invariants;
pub mod reconcile;
pub mod store;
pub mod temporal;

/// Service settings (constitution VIII: all from configuration). No `Debug`: holds the ingest
/// credential.
#[derive(Clone)]
pub struct ControlApiConfig {
    /// The one fixed owner until sign-in exists (data-model.md Run.owner_id). Every public
    /// request runs with `app.owner_id` set to this value.
    pub owner_id: String,
    /// Maximum prompt length in Unicode scalar values (`str::chars`), not bytes
    /// (data-model.md Run.prompt).
    pub max_prompt_chars: usize,
    /// Maximum number of runs in state `running` (FR-007b). A start at this count gets `429`.
    pub max_running_runs: u32,
    /// Most runs in one page of `GET /v1/runs`, also the page size if the client sends no
    /// `limit`. A larger `limit` gets this many.
    pub max_page_size: u32,
    /// Service credential of the ingest API. Callers send `Authorization: Bearer <value>`.
    pub ingest_token: String,
    /// Origins allowed to call the public API (`/v1`) from a browser (CORS). Empty: no CORS
    /// headers. The ingest API (`/internal/v1`) never gets CORS headers.
    pub cors_allowed_origins: Vec<String>,
}

/// Input of `agent-runtime.RunWorkflow` (contracts/internal-contracts.md §1): JSON
/// `{ runId, ownerId, prompt }`.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunWorkflowInput {
    pub run_id: String,
    pub owner_id: String,
    pub prompt: String,
}

/// Outcome of a successful [`WorkflowStarter::start_run`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Started {
    /// This call started the workflow.
    New,
    /// The workflow `run-<runId>` already existed (running or closed); nothing was started.
    Existing,
}

/// A failed [`WorkflowStarter::start_run`] (T203). The texts hold no prompt.
///
/// Rule: only a definite rejection ends the run `failed`. If the outcome is unknown, the
/// workflow may have started: the run stays `running`, and the reconciler starts the workflow
/// (`Started::New`) or describes it (`Started::Existing`). A second start is idempotent
/// (workflow ID `run-<runId>`), so no run gets two workflows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StartError {
    /// Temporal answered and did not start the workflow, or the start was never sent (e.g.
    /// the input cannot be encoded). The workflow does not exist.
    Rejected(String),
    /// No definite answer (e.g. the call timed out, the connection broke, or the server
    /// reported an internal or unknown error). The workflow may exist.
    Unknown(String),
}

impl std::fmt::Display for StartError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Rejected(e) => write!(f, "start rejected: {e}"),
            Self::Unknown(e) => write!(f, "start outcome unknown: {e}"),
        }
    }
}

/// Boxed future returned by [`WorkflowStarter`] (keeps the trait object-safe).
pub type StartFuture<'a> = Pin<Box<dyn Future<Output = Result<Started, StartError>> + Send + 'a>>;

/// Outcome of a successful [`WorkflowStarter::stop_run`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stopped {
    /// The `stop` signal reached the running workflow.
    Signaled,
    /// No running workflow `run-<runId>` exists (never started, or already closed). Nothing
    /// was signaled.
    NotRunning,
}

/// Boxed future returned by [`WorkflowStarter::stop_run`].
pub type StopFuture<'a> = Pin<Box<dyn Future<Output = Result<Stopped, String>> + Send + 'a>>;

/// Status of the workflow `run-<runId>` (T183).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WorkflowStatus {
    /// The workflow runs (or its status is not final).
    Running,
    /// The workflow is closed. The final state is its result `{ state, failureReason? }`, or
    /// `failed` with a readable reason if it ended without a result (failed, timed out,
    /// canceled, terminated).
    Closed(store::FinalState),
    /// No workflow `run-<runId>` exists.
    NotFound,
}

/// Boxed future returned by [`WorkflowStarter::describe_run`].
pub type DescribeFuture<'a> =
    Pin<Box<dyn Future<Output = Result<WorkflowStatus, String>> + Send + 'a>>;

/// Starts and stops `RunWorkflow` with workflow ID `run-<runId>`
/// (contracts/internal-contracts.md §1). [`temporal::TemporalStarter`] implements it in
/// production; tests use a fake.
pub trait WorkflowStarter: Send + Sync + 'static {
    fn start_run(&self, input: RunWorkflowInput) -> StartFuture<'_>;
    /// Sends the `stop` signal (no payload) to the workflow of the run.
    fn stop_run(&self, run_id: String) -> StopFuture<'_>;
    /// Reads the status of the workflow of the run (T183: the reconciler ends a run whose
    /// workflow is closed).
    fn describe_run(&self, run_id: String) -> DescribeFuture<'_>;
}

/// The two routers of the service (T190): the public API (`/v1/runs...`) and the ingest API
/// (`/internal/v1/runs/...`). The service serves each on its own port; only the public port has
/// an edge.
pub struct Routers {
    pub public: axum::Router,
    pub ingest: axum::Router,
}

impl Routers {
    /// Adds `GET /internal/v1/invariants` and `GET /internal/v1/health` (spec 002, FR-022) to the
    /// internal (ingest) router only. The public router never serves them.
    pub fn with_probes(self, probes: Arc<invariants::Probes>) -> Self {
        Self {
            public: self.public,
            ingest: self.ingest.merge(invariants::router(probes)),
        }
    }
}

/// Builds both routers. They share one state. `pool` connects as `control_api_runtime`.
pub fn routers(
    config: ControlApiConfig,
    pool: sqlx::PgPool,
    starter: Arc<dyn WorkflowStarter>,
) -> Routers {
    routers_with_meter(
        config,
        pool,
        starter,
        &telemetry::meter(http::metrics::METER_NAME),
    )
}

/// Same as [`routers`] with an explicit meter (tests use an in-memory exporter).
pub fn routers_with_meter(
    config: ControlApiConfig,
    pool: sqlx::PgPool,
    starter: Arc<dyn WorkflowStarter>,
    meter: &telemetry::RedactingMeter,
) -> Routers {
    let state = Arc::new(http::AppState {
        config,
        store: store::RunStore::new(pool),
        starter,
        metrics: http::metrics::Metrics::new(meter),
    });
    Routers {
        public: http::public_router(state.clone()),
        ingest: http::ingest_router(state),
    }
}
