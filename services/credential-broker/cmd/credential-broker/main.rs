//! credential-broker entry point.
//!
//! Modes (first argument): `serve` (default) and `migrate` (admin process, factor XII).
//! `serve` also runs the invariant probe timer (spec 002, FR-022): it fills
//! `GET /internal/v1/invariants` and `GET /internal/v1/health` on the token API port.
//! Exit codes: 0 ok, 1 runtime or configuration failure, 2 usage error.
//! Messages never hold secret values.

use std::future::IntoFuture;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use credential_broker::config::{self, ConfigError, ServeConfig};
use credential_broker::invariants::{Prober, Probes};
use credential_broker::sweep::Sweeper;
use credential_broker::{CredentialKind, app};
use sqlx::postgres::PgPoolOptions;
use tokio::sync::watch;

const USAGE: &str = "usage: credential-broker [serve|migrate]";
const CONNECT_ATTEMPTS: u32 = 10;
const CONNECT_DELAY: Duration = Duration::from_secs(3);
const ACQUIRE_TIMEOUT: Duration = Duration::from_secs(5);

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
            eprintln!("credential-broker {mode}: {message}");
            ExitCode::from(1)
        }
    }
}

/// Connects with a bounded retry, so a pod that starts before the database exits cleanly and restarts.
async fn connect(url: &str, max_connections: u32) -> Result<sqlx::PgPool, String> {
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
    let pool = connect(&url, 1).await?;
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
    let cfg = ServeConfig::from_env();
    let telemetry_cfg = telemetry::Config::from_env();
    let (cfg, telemetry_cfg) = match (cfg, telemetry_cfg) {
        (Ok(c), Ok(t)) => (c, t),
        (c, t) => {
            let mut all = c.err().unwrap_or_default();
            if let Err(telemetry::ConfigError::Missing(names)) = t {
                all.missing.extend(names);
            }
            return Err(ConfigError { ..all }.to_string());
        }
    };
    let _guard = telemetry::init(&telemetry_cfg).map_err(|e| format!("telemetry: {e}"))?;
    let kind = cfg.broker.credential_kind;
    if !config::credential_shape_ok(kind, &cfg.broker.credential) {
        let expected = match kind {
            CredentialKind::ApiKey => "sk-ant-api",
            CredentialKind::SubscriptionToken => config::SUBSCRIPTION_TOKEN_PREFIX,
        };
        tracing::warn!(
            "credential does not start with the usual prefix {expected} for its kind; check the Secret"
        );
    }
    let pool = connect(&cfg.database_url, cfg.pool_size).await?;
    // Two listeners (T188): sandboxes reach only the proxy port (network policy).
    let proxy_listener = tokio::net::TcpListener::bind(cfg.listen_addr)
        .await
        .map_err(|e| format!("cannot bind listen address: {e}"))?;
    let token_listener = tokio::net::TcpListener::bind(cfg.token_api_listen_addr)
        .await
        .map_err(|e| format!("cannot bind token API listen address: {e}"))?;
    tracing::info!(
        proxy_addr = %cfg.listen_addr,
        token_api_addr = %cfg.token_api_listen_addr,
        "credential-broker listening"
    );
    // Invariant probe and database health (spec 002, FR-022): at startup, then at an interval.
    // Readiness and liveness stay on the TCP port: the result is a signal, not an outage.
    let probes = Arc::new(Probes::new(cfg.invariants.interval));
    let (probe_stop, probe_rx) = watch::channel(false);
    let prober = tokio::spawn(
        Prober::new(
            pool.clone(),
            probes.clone(),
            cfg.invariants,
            &telemetry::meter("credential-broker"),
        )
        .run(probe_rx),
    );
    // Audit sweeper (spec 002, T095; P-AUDIT-03): ends old pending records, at startup and then
    // at an interval. It stops with the probe.
    let sweeper = tokio::spawn(
        Sweeper::new(
            pool.clone(),
            cfg.sweep,
            &telemetry::meter("credential-broker"),
        )
        .run(probe_stop.subscribe()),
    );
    let apps = app(cfg.broker, pool).with_probes(probes);
    let (stop_tx, stop_rx) = watch::channel(());
    tokio::spawn(async move {
        shutdown_signal().await;
        let _ = stop_tx.send(());
    });
    let stopped = |mut rx: watch::Receiver<()>| async move {
        let _ = rx.changed().await;
    };
    let proxy = axum::serve(proxy_listener, apps.proxy)
        .with_graceful_shutdown(stopped(stop_rx.clone()))
        .into_future();
    let tokens = axum::serve(token_listener, apps.token_api)
        .with_graceful_shutdown(stopped(stop_rx))
        .into_future();
    let served = tokio::try_join!(proxy, tokens).map_err(|e| format!("server error: {e}"));
    let _ = probe_stop.send(true);
    prober.abort();
    sweeper.abort();
    served?;
    tracing::info!("credential-broker stopped");
    Ok(())
}

async fn shutdown_signal() {
    use tokio::signal::unix::{SignalKind, signal};
    let mut term = signal(SignalKind::terminate()).expect("install SIGTERM handler");
    tokio::select! {
        _ = term.recv() => {}
        _ = tokio::signal::ctrl_c() => {}
    }
}
