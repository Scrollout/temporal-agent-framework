//! control-api entry point (T055).
//!
//! Modes (first argument):
//! - `serve` (default): reads the configuration, connects to PostgreSQL as `control_api_app`
//!   and to Temporal, and serves the public API and the ingest API, each on its own port (T190:
//!   only the public port has an edge). A reconciler starts the workflow
//!   of runs that have none (T121). SIGTERM or SIGINT stops it: no new
//!   connections, open requests get a bounded drain time, then telemetry is flushed.
//!   An invariant probe timer (spec 002, FR-022) fills `GET /internal/v1/invariants` and
//!   `GET /internal/v1/health` on the ingest port.
//! - `migrate` (admin process, factor XII; the T026 Job): applies the embedded `migrations/`
//!   with the login from `DATABASE_URL` (`control_api`), then exits.
//!
//! Exit codes: 0 ok, 1 runtime or configuration failure, 2 usage error.
//! Messages never hold secret values.

use std::future::IntoFuture;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use control_api::config::{self, MigrateConfig, ServeConfig};
use control_api::invariants::{Prober, Probes};
use control_api::temporal::{TemporalHealthCheck, TemporalStarter};
use sqlx::postgres::PgPoolOptions;
use temporalio_client::{Client, ClientOptions, ConnectionOptions, Url};
use tokio::sync::watch;

const USAGE: &str = "usage: control-api [serve|migrate]";
const IDENTITY: &str = "control-api";

/// Bounded retry of a database connection (T193: values from configuration).
struct DbConnect {
    attempts: u32,
    delay: Duration,
    acquire_timeout: Duration,
}

#[tokio::main]
async fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    let mode = args.next().unwrap_or_else(|| "serve".to_owned());
    if args.next().is_some() {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    }
    let result = match mode.as_str() {
        "serve" => serve().await,
        "migrate" => migrate().await,
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("control-api {mode}: {message}");
            ExitCode::from(1)
        }
    }
}

/// Connects with a bounded retry, so a pod that starts before the database exits and restarts.
async fn connect_db(
    url: &str,
    max_connections: u32,
    retry: &DbConnect,
) -> Result<sqlx::PgPool, String> {
    let attempts = retry.attempts;
    let mut last = String::new();
    for attempt in 1..=attempts {
        let pool = PgPoolOptions::new()
            .max_connections(max_connections)
            .acquire_timeout(retry.acquire_timeout)
            .connect(url)
            .await;
        match pool {
            Ok(pool) => return Ok(pool),
            // Error text of sqlx names the cause; the URL is not part of it.
            Err(e) => last = e.to_string(),
        }
        eprintln!("database connection attempt {attempt}/{attempts} failed: {last}");
        if attempt < attempts {
            tokio::time::sleep(retry.delay).await;
        }
    }
    Err(format!("cannot connect to the database: {last}"))
}

async fn migrate() -> Result<(), String> {
    let cfg = MigrateConfig::from_env().map_err(|e| e.to_string())?;
    let retry = DbConnect {
        attempts: cfg.connect_attempts,
        delay: cfg.connect_delay,
        acquire_timeout: cfg.db_acquire_timeout,
    };
    let pool = connect_db(&cfg.database_url, 1, &retry).await?;
    let migrator = sqlx::migrate!("./migrations");
    migrator
        .run(&pool)
        .await
        .map_err(|e| format!("migration failed: {e}"))?;
    let versions: Vec<String> = migrator
        .iter()
        .filter(|m| m.migration_type.is_up_migration())
        .map(|m| m.version.to_string())
        .collect();
    println!(
        "migrations ok: up to date at versions {}",
        versions.join(", ")
    );
    Ok(())
}

async fn serve() -> Result<(), String> {
    let (cfg, telemetry_cfg) = match (ServeConfig::from_env(), telemetry::Config::from_env()) {
        (Ok(c), Ok(t)) => (c, t),
        (c, t) => {
            let mut all = c.err().unwrap_or_default();
            if let Err(telemetry::ConfigError::Missing(names)) = t {
                all.missing.extend(names);
            }
            return Err(all.to_string());
        }
    };
    let _guard = telemetry::init(&telemetry_cfg).map_err(|e| format!("telemetry: {e}"))?;
    let mut shutdown = shutdown_signal();

    let retry = DbConnect {
        attempts: cfg.startup.connect_attempts,
        delay: cfg.startup.connect_delay,
        acquire_timeout: cfg.startup.db_acquire_timeout,
    };
    let pool = connect_db(&cfg.database_url, cfg.pool_size, &retry).await?;
    let Some(client) = connect_temporal(&cfg.temporal, &cfg.startup, &mut shutdown).await? else {
        tracing::info!("shutdown requested before the Temporal connection was ready");
        return Ok(());
    };
    let temporal_health = Arc::new(TemporalHealthCheck::new(
        client.clone(),
        &cfg.temporal.namespace,
        &cfg.temporal.task_queue_prefix,
    ));
    let starter: Arc<dyn control_api::WorkflowStarter> = Arc::new(TemporalStarter::new(
        client,
        &cfg.temporal.task_queue_prefix,
        cfg.temporal.timeouts,
    ));

    let listener = tokio::net::TcpListener::bind(cfg.listen_addr)
        .await
        .map_err(|e| format!("cannot bind listen address: {e}"))?;
    let ingest_listener = tokio::net::TcpListener::bind(cfg.ingest_listen_addr)
        .await
        .map_err(|e| format!("cannot bind ingest listen address: {e}"))?;
    tracing::info!(
        addr = %cfg.listen_addr,
        ingest_addr = %cfg.ingest_listen_addr,
        namespace = %cfg.temporal.namespace,
        task_queue = %control_api::temporal::task_queue_name(&cfg.temporal.task_queue_prefix),
        "control-api listening"
    );

    // Starts the workflow of runs that have none (T121): at startup, then at an interval.
    let reconciler = tokio::spawn(control_api::reconcile::run(
        control_api::store::RunStore::new(pool.clone()),
        starter.clone(),
        cfg.api.owner_id.clone(),
        cfg.reconcile,
        shutdown.clone(),
    ));

    // Invariant probe and dependency health (spec 002, FR-022): at startup, then at an interval.
    // Readiness and liveness stay on the TCP port: the result is a signal, not an outage.
    let probes = Arc::new(Probes::new(cfg.invariants.interval));
    let prober = tokio::spawn(
        Prober::new(
            pool.clone(),
            probes.clone(),
            cfg.invariants,
            cfg.api.max_running_runs,
            temporal_health,
            &telemetry::meter(control_api::http::metrics::METER_NAME),
        )
        .run(shutdown.clone()),
    );

    let routers = control_api::routers(cfg.api, pool, starter).with_probes(probes);
    let graceful = |mut stop: watch::Receiver<bool>, api: &'static str| async move {
        let _ = stop.wait_for(|s| *s).await;
        tracing::info!(api, "shutdown signal received: draining open requests");
    };
    let public = axum::serve(listener, routers.public)
        .with_graceful_shutdown(graceful(shutdown.clone(), "public"))
        .into_future();
    let ingest = axum::serve(ingest_listener, routers.ingest)
        .with_graceful_shutdown(graceful(shutdown.clone(), "ingest"))
        .into_future();
    let drain_timeout = cfg.drain_timeout;
    let drain_deadline = async {
        let _ = shutdown.wait_for(|s| *s).await;
        tokio::time::sleep(drain_timeout).await;
    };
    tokio::select! {
        result = async { tokio::try_join!(public, ingest) } => {
            result.map_err(|e| format!("server error: {e}"))?;
        }
        () = drain_deadline => tracing::info!(
            "drain time of {} s ended: closing open requests",
            drain_timeout.as_secs()
        ),
    }
    reconciler.abort();
    prober.abort();
    tracing::info!("control-api stopped");
    Ok(())
}

/// Connects with a bounded retry, so a pod that starts before Temporal restarts cleanly after the
/// last attempt. Returns `None` if a shutdown signal arrives first.
async fn connect_temporal(
    temporal: &config::TemporalConfig,
    startup: &config::StartupConfig,
    shutdown: &mut watch::Receiver<bool>,
) -> Result<Option<Client>, String> {
    let attempts = startup.connect_attempts;
    let target =
        Url::parse(&temporal.address).map_err(|_| "Temporal address is not a URL".to_owned())?;
    let mut last = String::new();
    for attempt in 1..=attempts {
        let connection = ConnectionOptions::new(target.clone())
            .identity(IDENTITY.to_owned())
            .connect_timeout(startup.temporal_connect_timeout)
            .build();
        let client_options = ClientOptions::new(temporal.namespace.as_str()).build();
        tokio::select! {
            result = Client::connect(connection, client_options) => match result {
                Ok(client) => return Ok(Some(client)),
                Err(e) => last = e.to_string(),
            },
            _ = shutdown.wait_for(|stop| *stop) => return Ok(None),
        }
        eprintln!("Temporal connection attempt {attempt}/{attempts} failed: {last}");
        if attempt < attempts {
            tokio::select! {
                _ = tokio::time::sleep(startup.connect_delay) => {}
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
