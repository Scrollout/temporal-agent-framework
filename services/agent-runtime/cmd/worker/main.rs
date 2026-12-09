//! agent-runtime worker entry point (T043).
//!
//! Reads the configuration from the environment, connects to Temporal, and polls the task queue
//! `<prefix>.runs` with `agent-runtime.RunWorkflow` and its activities. SIGTERM or SIGINT starts
//! a graceful shutdown: the worker stops polling and waits for running activities at most
//! `AGENT_RUNTIME_SHUTDOWN_GRACE_SECONDS` (T154). Then the SDK cancels them: a running
//! `executeInSandbox` keeps its pod and ends with a retryable failure, so another worker retries
//! it at once and reattaches ([`agent_runtime::worker`]). Last, telemetry is flushed.
//!
//! Exit codes: 0 clean shutdown, 1 configuration or runtime failure. Messages never hold secret
//! values.

use std::process::ExitCode;
use std::time::Duration;

use agent_runtime::activities::{RunActivities, sandbox::SandboxService, token::TokenService};
use agent_runtime::config::WorkerSettings;
use temporalio_client::{Client, ClientOptions, ConnectionOptions};
use temporalio_sdk::{Runtime, Worker};
use tokio::sync::watch;

const CONNECT_ATTEMPTS: u32 = 10;
const CONNECT_DELAY: Duration = Duration::from_secs(3);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
const IDENTITY: &str = "agent-runtime-worker";

#[tokio::main]
async fn main() -> ExitCode {
    match run().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("agent-runtime worker: {message}");
            ExitCode::from(1)
        }
    }
}

async fn run() -> Result<(), String> {
    let settings = WorkerSettings::from_env().map_err(|e| e.to_string())?;
    let _guard = telemetry::init(&settings.telemetry).map_err(|e| format!("telemetry: {e}"))?;

    let mut shutdown = shutdown_signal();
    let kube = kube::Client::try_default()
        .await
        .map_err(|e| format!("cannot build the Kubernetes client: {e}"))?;
    let tokens = TokenService::new(&settings.token, kube.clone())
        .map_err(|e| format!("cannot build the broker client: {e}"))?;
    let sandbox = SandboxService::new(settings.sandbox.clone(), settings.execute.clone(), kube)
        .map_err(|e| format!("cannot build the control-api ingest client: {e}"))?;

    let Some(client) = connect(&settings, &mut shutdown).await? else {
        tracing::info!("shutdown requested before the Temporal connection was ready");
        return Ok(());
    };

    let task_queue = settings.temporal.task_queue();
    let runtime = Runtime::from_current_tokio(Default::default())
        .map_err(|e| format!("cannot start the Temporal runtime: {e}"))?;
    let options = agent_runtime::worker::options(
        &task_queue,
        RunActivities::new(tokens, sandbox),
        settings.shutdown_grace,
    )?;
    let worker = Worker::new(&runtime, client, options)
        .map_err(|e| format!("cannot create the worker: {e}"))?;

    tracing::info!(
        task_queue = %task_queue,
        namespace = %settings.temporal.namespace,
        shutdown_grace_seconds = settings.shutdown_grace.as_secs(),
        "agent-runtime worker polling"
    );
    worker
        .run_until(async move {
            let _ = shutdown.wait_for(|stop| *stop).await;
            tracing::info!("shutdown signal received: stopping the worker");
        })
        .await
        .map_err(|e| format!("worker failed: {e}"))?;
    tracing::info!("agent-runtime worker stopped");
    Ok(())
}

/// Connects with a bounded retry, so a pod that starts before Temporal restarts cleanly after the
/// last attempt. Returns `None` if a shutdown signal arrives first.
async fn connect(
    settings: &WorkerSettings,
    shutdown: &mut watch::Receiver<bool>,
) -> Result<Option<Client>, String> {
    let target = reqwest::Url::parse(&settings.temporal.address)
        .map_err(|_| "Temporal address is not a URL".to_owned())?;
    let mut last = String::new();
    for attempt in 1..=CONNECT_ATTEMPTS {
        let connection = ConnectionOptions::new(target.clone())
            .identity(IDENTITY.to_owned())
            .connect_timeout(CONNECT_TIMEOUT)
            .build();
        let client_options = ClientOptions::new(settings.temporal.namespace.as_str()).build();
        tokio::select! {
            result = Client::connect(connection, client_options) => match result {
                Ok(client) => return Ok(Some(client)),
                Err(e) => last = e.to_string(),
            },
            _ = shutdown.wait_for(|stop| *stop) => return Ok(None),
        }
        eprintln!("Temporal connection attempt {attempt}/{CONNECT_ATTEMPTS} failed: {last}");
        if attempt < CONNECT_ATTEMPTS {
            tokio::select! {
                _ = tokio::time::sleep(CONNECT_DELAY) => {}
                _ = shutdown.wait_for(|stop| *stop) => return Ok(None),
            }
        }
    }
    Err(format!("cannot connect to Temporal: {last}"))
}

/// A watch that turns `true` at the first SIGTERM or SIGINT.
fn shutdown_signal() -> watch::Receiver<bool> {
    use tokio::signal::unix::{SignalKind, signal};
    let (tx, rx) = watch::channel(false);
    let mut term = signal(SignalKind::terminate()).expect("install SIGTERM handler");
    tokio::spawn(async move {
        tokio::select! {
            _ = term.recv() => {}
            _ = tokio::signal::ctrl_c() => {}
        }
        let _ = tx.send(true);
    });
    rx
}
