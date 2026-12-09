//! control-api entry point (T055).
//!
//! Modes (first argument):
//! - `serve` (default): reads the configuration, connects to PostgreSQL as `control_api_app`
//!   and to Temporal, and serves the public and ingest APIs. A reconciler starts the workflow
//!   of runs that have none (T121). SIGTERM or SIGINT stops it: no new
//!   connections, open requests get a bounded drain time, then telemetry is flushed.
//! - `migrate` (admin process, factor XII; the T026 Job): applies the embedded `migrations/`
//!   with the login from `DATABASE_URL` (`control_api`), then exits.
//!
//! Exit codes: 0 ok, 1 runtime or configuration failure, 2 usage error.
//! Messages never hold secret values.

use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use control_api::config::{self, ServeConfig};
use control_api::temporal::TemporalStarter;
use sqlx::postgres::PgPoolOptions;
use temporalio_client::{Client, ClientOptions, ConnectionOptions, Url};
use tokio::sync::watch;

const USAGE: &str = "usage: control-api [serve|migrate]";
const CONNECT_ATTEMPTS: u32 = 10;
const CONNECT_DELAY: Duration = Duration::from_secs(3);
const ACQUIRE_TIMEOUT: Duration = Duration::from_secs(5);
const TEMPORAL_CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
const IDENTITY: &str = "control-api";
/// Time open requests get after a stop signal. Event streams never end by themselves; clients
/// reconnect with `Last-Event-ID`. Below the default pod termination grace period (30 s).
const DRAIN_TIMEOUT: Duration = Duration::from_secs(10);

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
async fn connect_db(url: &str, max_connections: u32) -> Result<sqlx::PgPool, String> {
    let mut last = String::new();
    for attempt in 1..=CONNECT_ATTEMPTS {
        let pool = PgPoolOptions::new()
            .max_connections(max_connections)
            .acquire_timeout(ACQUIRE_TIMEOUT)
            .connect(url)
            .await;
        match pool {
            Ok(pool) => return Ok(pool),
            // Error text of sqlx names the cause; the URL is not part of it.
            Err(e) => last = e.to_string(),
        }
        eprintln!("database connection attempt {attempt}/{CONNECT_ATTEMPTS} failed: {last}");
        if attempt < CONNECT_ATTEMPTS {
            tokio::time::sleep(CONNECT_DELAY).await;
        }
    }
    Err(format!("cannot connect to the database: {last}"))
}

async fn migrate() -> Result<(), String> {
    let url = config::migrate_database_url(|k| std::env::var(k).ok()).map_err(|e| e.to_string())?;
    let pool = connect_db(&url, 1).await?;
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

    let pool = connect_db(&cfg.database_url, cfg.pool_size).await?;
    let Some(client) = connect_temporal(&cfg.temporal, &mut shutdown).await? else {
        tracing::info!("shutdown requested before the Temporal connection was ready");
        return Ok(());
    };
    let starter: Arc<dyn control_api::WorkflowStarter> = Arc::new(TemporalStarter::new(
        client,
        &cfg.temporal.task_queue_prefix,
    ));

    let listener = tokio::net::TcpListener::bind(cfg.listen_addr)
        .await
        .map_err(|e| format!("cannot bind listen address: {e}"))?;
    tracing::info!(
        addr = %cfg.listen_addr,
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

    let mut stop = shutdown.clone();
    let server = axum::serve(listener, control_api::app(cfg.api, pool, starter))
        .with_graceful_shutdown(async move {
            let _ = stop.wait_for(|s| *s).await;
            tracing::info!("shutdown signal received: draining open requests");
        });
    let drain_deadline = async {
        let _ = shutdown.wait_for(|s| *s).await;
        tokio::time::sleep(DRAIN_TIMEOUT).await;
    };
    tokio::select! {
        result = server => result.map_err(|e| format!("server error: {e}"))?,
        () = drain_deadline => tracing::info!(
            "drain time of {} s ended: closing open requests",
            DRAIN_TIMEOUT.as_secs()
        ),
    }
    reconciler.abort();
    tracing::info!("control-api stopped");
    Ok(())
}

/// Connects with a bounded retry, so a pod that starts before Temporal restarts cleanly after the
/// last attempt. Returns `None` if a shutdown signal arrives first.
async fn connect_temporal(
    temporal: &config::TemporalConfig,
    shutdown: &mut watch::Receiver<bool>,
) -> Result<Option<Client>, String> {
    let target =
        Url::parse(&temporal.address).map_err(|_| "Temporal address is not a URL".to_owned())?;
    let mut last = String::new();
    for attempt in 1..=CONNECT_ATTEMPTS {
        let connection = ConnectionOptions::new(target.clone())
            .identity(IDENTITY.to_owned())
            .connect_timeout(TEMPORAL_CONNECT_TIMEOUT)
            .build();
        let client_options = ClientOptions::new(temporal.namespace.as_str()).build();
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
