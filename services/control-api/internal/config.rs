//! Startup configuration (T055; constitution VIII: all from the environment, no default hosts or
//! names).
//!
//! Errors name variables only. They never hold a value, and never the ingest credential.

use std::fmt;
use std::net::SocketAddr;
use std::time::Duration;

use crate::ControlApiConfig;
use crate::invariants::InvariantConfig;
use crate::reconcile::ReconcileConfig;
use crate::temporal::TemporalTimeouts;

pub const ENV_DATABASE_URL: &str = "DATABASE_URL";
pub const ENV_LISTEN_ADDR: &str = "CONTROL_API_LISTEN_ADDR";
/// Address of the ingest API (`/internal/v1`): its own port, never behind an edge (T190).
pub const ENV_INGEST_LISTEN_ADDR: &str = "CONTROL_API_INGEST_LISTEN_ADDR";
pub const ENV_DB_POOL_SIZE: &str = "CONTROL_API_DB_POOL_SIZE";
pub const ENV_OWNER_ID: &str = "CONTROL_API_OWNER_ID";
pub const ENV_MAX_PROMPT_CHARS: &str = "CONTROL_API_MAX_PROMPT_CHARS";
pub const ENV_MAX_RUNNING_RUNS: &str = "CONTROL_API_MAX_RUNNING_RUNS";
pub const ENV_MAX_PAGE_SIZE: &str = "CONTROL_API_MAX_PAGE_SIZE";
pub const ENV_INGEST_TOKEN_FILE: &str = "CONTROL_API_INGEST_TOKEN_FILE";
pub const ENV_CORS_ALLOWED_ORIGINS: &str = "CONTROL_API_CORS_ALLOWED_ORIGINS";
pub const ENV_TEMPORAL_ADDRESS: &str = "CONTROL_API_TEMPORAL_ADDRESS";
pub const ENV_TEMPORAL_NAMESPACE: &str = "CONTROL_API_TEMPORAL_NAMESPACE";
pub const ENV_TASK_QUEUE_PREFIX: &str = "CONTROL_API_TASK_QUEUE_PREFIX";
pub const ENV_RECONCILE_INTERVAL_SECS: &str = "CONTROL_API_RECONCILE_INTERVAL_SECS";
pub const ENV_RECONCILE_MIN_AGE_SECS: &str = "CONTROL_API_RECONCILE_MIN_AGE_SECS";
/// Upper bound of one workflow start call (`POST /v1/runs`, reconciler), whole seconds.
pub const ENV_START_TIMEOUT_SECS: &str = "CONTROL_API_START_TIMEOUT_SECS";
/// Upper bound of one stop signal call (`POST /v1/runs/{id}/stop`), whole seconds.
pub const ENV_STOP_TIMEOUT_SECS: &str = "CONTROL_API_STOP_TIMEOUT_SECS";
/// Upper bound of one workflow describe and result read (reconciler), whole seconds.
pub const ENV_DESCRIBE_TIMEOUT_SECS: &str = "CONTROL_API_DESCRIBE_TIMEOUT_SECS";
/// Time open requests get after SIGTERM, whole seconds. Linked to
/// `terminationGracePeriodSeconds` of `deploy/base/deployment.yaml` (T193, as T164).
pub const ENV_DRAIN_TIMEOUT_SECS: &str = "CONTROL_API_DRAIN_TIMEOUT_SECS";
/// Connection attempts at startup, for the database and for Temporal each.
pub const ENV_CONNECT_ATTEMPTS: &str = "CONTROL_API_CONNECT_ATTEMPTS";
/// Wait between two connection attempts at startup, whole seconds.
pub const ENV_CONNECT_DELAY_SECS: &str = "CONTROL_API_CONNECT_DELAY_SECS";
/// Longest wait for a database connection (pool acquire and connect), whole seconds.
pub const ENV_DB_ACQUIRE_TIMEOUT_SECS: &str = "CONTROL_API_DB_ACQUIRE_TIMEOUT_SECS";
/// Longest wait for one Temporal connection attempt, whole seconds.
pub const ENV_TEMPORAL_CONNECT_TIMEOUT_SECS: &str = "CONTROL_API_TEMPORAL_CONNECT_TIMEOUT_SECS";

/// Time between two invariant probes (spec 002, data-model.md `InvariantProbe.interval_seconds`).
/// Optional: default [`DEFAULT_PROBE_INTERVAL_SECS`]. The same default in each environment.
pub const ENV_PROBE_INTERVAL_SECONDS: &str = "INVARIANT_PROBE_INTERVAL_SECONDS";
/// A `running` run older than this is a `P-REC-01` violation (data-model.md
/// `InvariantProbe.max_run_age_seconds`). Optional: default [`DEFAULT_MAX_RUN_AGE_SECS`].
pub const ENV_MAX_RUN_AGE_SECONDS: &str = "INVARIANT_MAX_RUN_AGE_SECONDS";
/// Default probe interval: 5 min.
pub const DEFAULT_PROBE_INTERVAL_SECS: u64 = 300;
/// Default maximum run age: the 60 min bound of `executeInSandbox` plus 30 min margin.
pub const DEFAULT_MAX_RUN_AGE_SECS: u64 = 5400;
/// Bounds of the probe interval: at least 60 s (contracts/invariant-probe.md), at most 1 day.
const PROBE_INTERVAL_SECS: (u64, u64) = (60, 86_400);
/// Bounds of the maximum run age: 1 min to 7 days (the SQL argument is an `integer`).
const MAX_RUN_AGE_SECS: (u64, u64) = (60, 604_800);

/// Bounds of the Temporal call timeouts (start, stop, describe), in seconds.
const TEMPORAL_CALL_SECS: (u64, u64) = (1, 60);
/// Bounds of the startup retry values.
const CONNECT_ATTEMPTS: (u64, u64) = (1, 30);
const CONNECT_DELAY_SECS: (u64, u64) = (1, 30);
const CONNECT_TIMEOUT_SECS: (u64, u64) = (1, 60);
/// Upper bound of [`ENV_DRAIN_TIMEOUT_SECS`]: 10 s + 15 s flush + 5 s slack = 30 s, the
/// `terminationGracePeriodSeconds`. If you raise it: raise that value too. A test checks this.
pub const MAX_DRAIN_TIMEOUT_SECS: u64 = 10;
/// Longest telemetry flush at exit: traces, logs and metrics, 5 s each (`libs/telemetry`).
const TELEMETRY_FLUSH: Duration = Duration::from_secs(15);
/// Time for the end of the reconciler and the process exit.
const SHUTDOWN_SLACK: Duration = Duration::from_secs(5);
/// `terminationGracePeriodSeconds` of `deploy/base/deployment.yaml` (a test reads the file).
const TERMINATION_GRACE_PERIOD_SECONDS: u64 = 30;
const _: () = assert!(
    MAX_DRAIN_TIMEOUT_SECS + TELEMETRY_FLUSH.as_secs() + SHUTDOWN_SLACK.as_secs()
        <= TERMINATION_GRACE_PERIOD_SECONDS
);

/// Pool size when `CONTROL_API_DB_POOL_SIZE` is unset. All open event streams share one
/// connection (PostgreSQL LISTEN, T180); requests use the others.
pub const DEFAULT_DB_POOL_SIZE: u32 = 10;
/// Smallest pool size: one connection for the shared listener, at least one for requests.
pub const MIN_DB_POOL_SIZE: u32 = 2;

/// Configuration error: variable names and fixed reasons only.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct ConfigError {
    pub missing: Vec<String>,
    pub invalid: Vec<String>,
}

impl ConfigError {
    pub fn is_empty(&self) -> bool {
        self.missing.is_empty() && self.invalid.is_empty()
    }
}

impl fmt::Display for ConfigError {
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

impl std::error::Error for ConfigError {}

/// Temporal connection of the service. control-api starts workflows; it runs no worker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TemporalConfig {
    /// Frontend URL, always with the `http` scheme (in-cluster traffic, no TLS).
    pub address: String,
    pub namespace: String,
    /// The agent-runtime task queue prefix; workflows go to `<prefix>.runs`.
    pub task_queue_prefix: String,
    /// Upper bounds of the start, stop and describe calls.
    pub timeouts: TemporalTimeouts,
}

/// Bounded connection retry at startup: a pod that starts before the database or Temporal
/// exits after the last attempt and restarts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StartupConfig {
    pub connect_attempts: u32,
    pub connect_delay: Duration,
    pub db_acquire_timeout: Duration,
    pub temporal_connect_timeout: Duration,
}

/// Settings of the `migrate` mode. No `Debug`: holds the database URL.
pub struct MigrateConfig {
    /// Login `control_api` (Secret `control-api-db-migrate`).
    pub database_url: String,
    pub connect_attempts: u32,
    pub connect_delay: Duration,
    pub db_acquire_timeout: Duration,
}

/// Settings of the `serve` mode. No `Debug`: holds the database URL and the ingest credential.
pub struct ServeConfig {
    /// Public API (`/v1`).
    pub listen_addr: SocketAddr,
    /// Ingest API (`/internal/v1`), on a port other than the public one (T190).
    pub ingest_listen_addr: SocketAddr,
    /// Login `control_api_app` (Secret `control-api-db-app`), never the migration login.
    pub database_url: String,
    pub pool_size: u32,
    pub temporal: TemporalConfig,
    pub api: ControlApiConfig,
    /// Run reconciler (T121).
    pub reconcile: ReconcileConfig,
    /// Connection retry at startup.
    pub startup: StartupConfig,
    /// Time open requests get after a stop signal (at most [`MAX_DRAIN_TIMEOUT_SECS`]).
    pub drain_timeout: Duration,
    /// Invariant probe and dependency health checks (spec 002, FR-022).
    pub invariants: InvariantConfig,
}

impl MigrateConfig {
    /// Loads from the process environment.
    pub fn from_env() -> Result<Self, ConfigError> {
        Self::load(|k| std::env::var(k).ok())
    }

    /// Reads `DATABASE_URL` and the database connect values for the `migrate` mode.
    pub fn load(lookup: impl Fn(&str) -> Option<String>) -> Result<Self, ConfigError> {
        let mut err = ConfigError::default();
        let mut get = |name: &str| {
            let v = non_blank(&lookup, name);
            if v.is_none() {
                err.missing.push(name.to_owned());
            }
            v
        };
        let database_url = get(ENV_DATABASE_URL);
        let attempts = get(ENV_CONNECT_ATTEMPTS);
        let delay = get(ENV_CONNECT_DELAY_SECS);
        let acquire = get(ENV_DB_ACQUIRE_TIMEOUT_SECS);
        let mut invalid = Vec::new();
        let attempts = count_in(
            attempts,
            ENV_CONNECT_ATTEMPTS,
            CONNECT_ATTEMPTS,
            &mut invalid,
        );
        let delay = secs_in(
            delay,
            ENV_CONNECT_DELAY_SECS,
            CONNECT_DELAY_SECS,
            &mut invalid,
        );
        let acquire = secs_in(
            acquire,
            ENV_DB_ACQUIRE_TIMEOUT_SECS,
            CONNECT_TIMEOUT_SECS,
            &mut invalid,
        );
        err.invalid = invalid;
        match (database_url, attempts, delay, acquire) {
            (Some(database_url), Some(connect_attempts), Some(connect_delay), Some(acquire))
                if err.is_empty() =>
            {
                Ok(Self {
                    database_url,
                    connect_attempts,
                    connect_delay,
                    db_acquire_timeout: acquire,
                })
            }
            _ => Err(err),
        }
    }
}

/// A whole number in `min..=max`. The error names the variable and the bounds, never the value.
fn bounded(
    value: Option<String>,
    name: &str,
    (min, max): (u64, u64),
    unit: &str,
    invalid: &mut Vec<String>,
) -> Option<u64> {
    value.and_then(|v| match v.parse::<u64>() {
        Ok(n) if (min..=max).contains(&n) => Some(n),
        _ => {
            invalid.push(format!(
                "{name} must be a whole number{unit} from {min} to {max}"
            ));
            None
        }
    })
}

fn secs_in(
    value: Option<String>,
    name: &str,
    bounds: (u64, u64),
    invalid: &mut Vec<String>,
) -> Option<Duration> {
    bounded(value, name, bounds, " of seconds", invalid).map(Duration::from_secs)
}

fn count_in(
    value: Option<String>,
    name: &str,
    bounds: (u64, u64),
    invalid: &mut Vec<String>,
) -> Option<u32> {
    // The bounds fit u32.
    bounded(value, name, bounds, "", invalid).map(|n| n as u32)
}

/// Reads the optional probe settings. Unset or blank gives the default.
fn invariant_config(
    lookup: &impl Fn(&str) -> Option<String>,
    invalid: &mut Vec<String>,
) -> InvariantConfig {
    let mut optional = |name: &str, default: u64, bounds: (u64, u64)| {
        let value = non_blank(lookup, name).or_else(|| Some(default.to_string()));
        secs_in(value, name, bounds, invalid).unwrap_or(Duration::from_secs(default))
    };
    InvariantConfig {
        interval: optional(
            ENV_PROBE_INTERVAL_SECONDS,
            DEFAULT_PROBE_INTERVAL_SECS,
            PROBE_INTERVAL_SECS,
        ),
        max_run_age: optional(
            ENV_MAX_RUN_AGE_SECONDS,
            DEFAULT_MAX_RUN_AGE_SECS,
            MAX_RUN_AGE_SECS,
        ),
    }
}

fn non_blank(lookup: &impl Fn(&str) -> Option<String>, name: &str) -> Option<String> {
    lookup(name)
        .map(|v| v.trim().to_owned())
        .filter(|v| !v.is_empty())
}

/// `host:port` or `http://host[:port]` becomes an `http://` URL. Anything else is rejected.
fn normalize_address(raw: &str) -> Option<String> {
    let candidate = if raw.contains("://") {
        raw.to_owned()
    } else {
        format!("http://{raw}")
    };
    let url = temporalio_client::Url::parse(&candidate).ok()?;
    let plain_path = matches!(url.path(), "" | "/");
    (url.scheme() == "http"
        && url.host_str().is_some()
        && plain_path
        && url.query().is_none()
        && url.username().is_empty())
    .then(|| candidate.trim_end_matches('/').to_owned())
}

fn is_valid_prefix(p: &str) -> bool {
    !p.is_empty()
        && !p.ends_with('.')
        && p.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

/// Parses the ingest credential file. A trailing newline is trimmed. Error text never holds the
/// value.
pub fn parse_ingest_token(raw: &str) -> Result<String, &'static str> {
    let value = raw.trim();
    if value.is_empty() {
        return Err("ingest credential file is empty");
    }
    if value.chars().any(char::is_whitespace) {
        return Err("ingest credential holds whitespace");
    }
    Ok(value.to_owned())
}

fn positive<T: std::str::FromStr + PartialOrd + Default>(
    value: Option<String>,
    name: &str,
    invalid: &mut Vec<String>,
) -> Option<T> {
    value.and_then(|v| match v.parse::<T>() {
        Ok(n) if n > T::default() => Some(n),
        _ => {
            invalid.push(format!("{name} must be a positive integer"));
            None
        }
    })
}

/// Parses the optional comma-separated origin list. Each entry is `scheme://host[:port]`: no
/// wildcard, path, query, or credentials. Unset or blank gives an empty list (no CORS).
fn parse_origins(raw: Option<String>, invalid: &mut Vec<String>) -> Vec<String> {
    let Some(raw) = raw else { return vec![] };
    let mut origins = Vec::new();
    for entry in raw.split(',').map(str::trim).filter(|e| !e.is_empty()) {
        let ok = temporalio_client::Url::parse(entry).is_ok_and(|u| {
            matches!(u.scheme(), "http" | "https")
                && u.host_str().is_some()
                && matches!(u.path(), "" | "/")
                && u.query().is_none()
                && u.fragment().is_none()
                && u.username().is_empty()
                && !entry.ends_with('/')
        });
        if ok {
            origins.push(entry.to_owned());
        } else {
            invalid.push(format!(
                "{ENV_CORS_ALLOWED_ORIGINS} must hold http(s)://host[:port] origins, comma-separated"
            ));
            return vec![];
        }
    }
    origins
}

impl ServeConfig {
    /// Loads from the process environment and the ingest credential file.
    pub fn from_env() -> Result<Self, ConfigError> {
        Self::load(|k| std::env::var(k).ok(), |p| std::fs::read_to_string(p))
    }

    /// Loads from any lookup and file reader. Reports every missing or invalid variable at once.
    pub fn load(
        lookup: impl Fn(&str) -> Option<String>,
        read_file: impl Fn(&str) -> std::io::Result<String>,
    ) -> Result<Self, ConfigError> {
        let mut err = ConfigError::default();
        let mut get = |name: &str| {
            let v = non_blank(&lookup, name);
            if v.is_none() {
                err.missing.push(name.to_owned());
            }
            v
        };
        let listen = get(ENV_LISTEN_ADDR);
        let ingest_listen = get(ENV_INGEST_LISTEN_ADDR);
        let database_url = get(ENV_DATABASE_URL);
        let owner_id = get(ENV_OWNER_ID);
        let max_prompt = get(ENV_MAX_PROMPT_CHARS);
        let max_running = get(ENV_MAX_RUNNING_RUNS);
        let max_page = get(ENV_MAX_PAGE_SIZE);
        let token_file = get(ENV_INGEST_TOKEN_FILE);
        let address = get(ENV_TEMPORAL_ADDRESS);
        let namespace = get(ENV_TEMPORAL_NAMESPACE);
        let prefix = get(ENV_TASK_QUEUE_PREFIX);
        let reconcile_interval = get(ENV_RECONCILE_INTERVAL_SECS);
        let reconcile_min_age = get(ENV_RECONCILE_MIN_AGE_SECS);
        let start_timeout = get(ENV_START_TIMEOUT_SECS);
        let stop_timeout = get(ENV_STOP_TIMEOUT_SECS);
        let describe_timeout = get(ENV_DESCRIBE_TIMEOUT_SECS);
        let drain_timeout = get(ENV_DRAIN_TIMEOUT_SECS);
        let connect_attempts = get(ENV_CONNECT_ATTEMPTS);
        let connect_delay = get(ENV_CONNECT_DELAY_SECS);
        let db_acquire_timeout = get(ENV_DB_ACQUIRE_TIMEOUT_SECS);
        let temporal_connect_timeout = get(ENV_TEMPORAL_CONNECT_TIMEOUT_SECS);
        let mut invalid = Vec::new();

        let start_timeout = secs_in(
            start_timeout,
            ENV_START_TIMEOUT_SECS,
            TEMPORAL_CALL_SECS,
            &mut invalid,
        );
        let stop_timeout = secs_in(
            stop_timeout,
            ENV_STOP_TIMEOUT_SECS,
            TEMPORAL_CALL_SECS,
            &mut invalid,
        );
        let describe_timeout = secs_in(
            describe_timeout,
            ENV_DESCRIBE_TIMEOUT_SECS,
            TEMPORAL_CALL_SECS,
            &mut invalid,
        );
        let drain_timeout = secs_in(
            drain_timeout,
            ENV_DRAIN_TIMEOUT_SECS,
            (0, MAX_DRAIN_TIMEOUT_SECS),
            &mut invalid,
        );
        let connect_attempts = count_in(
            connect_attempts,
            ENV_CONNECT_ATTEMPTS,
            CONNECT_ATTEMPTS,
            &mut invalid,
        );
        let connect_delay = secs_in(
            connect_delay,
            ENV_CONNECT_DELAY_SECS,
            CONNECT_DELAY_SECS,
            &mut invalid,
        );
        let db_acquire_timeout = secs_in(
            db_acquire_timeout,
            ENV_DB_ACQUIRE_TIMEOUT_SECS,
            CONNECT_TIMEOUT_SECS,
            &mut invalid,
        );
        let temporal_connect_timeout = secs_in(
            temporal_connect_timeout,
            ENV_TEMPORAL_CONNECT_TIMEOUT_SECS,
            CONNECT_TIMEOUT_SECS,
            &mut invalid,
        );

        let mut socket_addr = |value: Option<String>, name: &str| {
            value.and_then(|v| {
                v.parse::<SocketAddr>()
                    .map_err(|_| invalid.push(format!("{name} is not a host:port address")))
                    .ok()
            })
        };
        let listen_addr = socket_addr(listen, ENV_LISTEN_ADDR);
        let ingest_listen_addr = match (
            listen_addr,
            socket_addr(ingest_listen, ENV_INGEST_LISTEN_ADDR),
        ) {
            (Some(public), Some(ingest)) if public.port() == ingest.port() => {
                invalid.push(format!(
                    "{ENV_INGEST_LISTEN_ADDR} must use a port other than {ENV_LISTEN_ADDR}"
                ));
                None
            }
            (_, ingest) => ingest,
        };
        let max_prompt_chars = positive::<usize>(max_prompt, ENV_MAX_PROMPT_CHARS, &mut invalid);
        let max_running_runs = positive::<u32>(max_running, ENV_MAX_RUNNING_RUNS, &mut invalid);
        let max_page_size = positive::<u32>(max_page, ENV_MAX_PAGE_SIZE, &mut invalid);
        let reconcile_interval = positive::<u64>(
            reconcile_interval,
            ENV_RECONCILE_INTERVAL_SECS,
            &mut invalid,
        );
        // The minimum age MUST exceed the start timeout: a start in progress is never raced.
        // An invalid start timeout is reported on its own.
        let reconcile_min_age =
            positive::<u64>(reconcile_min_age, ENV_RECONCILE_MIN_AGE_SECS, &mut invalid).and_then(
                |secs| match start_timeout {
                    Some(start) if secs <= start.as_secs() => {
                        invalid.push(format!(
                    "{ENV_RECONCILE_MIN_AGE_SECS} must be greater than {ENV_START_TIMEOUT_SECS}"
                ));
                        None
                    }
                    _ => Some(secs),
                },
            );
        let pool_size = match non_blank(&lookup, ENV_DB_POOL_SIZE) {
            None => Some(DEFAULT_DB_POOL_SIZE),
            v => positive::<u32>(v, ENV_DB_POOL_SIZE, &mut invalid).and_then(|n| {
                if n >= MIN_DB_POOL_SIZE {
                    Some(n)
                } else {
                    invalid.push(format!(
                        "{ENV_DB_POOL_SIZE} must be at least {MIN_DB_POOL_SIZE}: one connection is the shared event listener"
                    ));
                    None
                }
            }),
        };
        let address = address.and_then(|a| {
            normalize_address(&a).or_else(|| {
                invalid.push(format!(
                    "{ENV_TEMPORAL_ADDRESS} must be host:port or an http://host:port URL"
                ));
                None
            })
        });
        let prefix = prefix.and_then(|p| {
            if is_valid_prefix(&p) {
                Some(p)
            } else {
                invalid.push(format!(
                    "{ENV_TASK_QUEUE_PREFIX} must hold letters, digits, '-', '_' or '.' and not end with '.'"
                ));
                None
            }
        });
        let ingest_token = token_file.and_then(|path| match read_file(&path) {
            Ok(raw) => parse_ingest_token(&raw)
                .map_err(|why| invalid.push(format!("{ENV_INGEST_TOKEN_FILE}: {why}")))
                .ok(),
            Err(e) => {
                invalid.push(format!(
                    "{ENV_INGEST_TOKEN_FILE}: cannot read file ({})",
                    e.kind()
                ));
                None
            }
        });
        let cors_allowed_origins =
            parse_origins(non_blank(&lookup, ENV_CORS_ALLOWED_ORIGINS), &mut invalid);
        let invariants = invariant_config(&lookup, &mut invalid);
        err.invalid = invalid;

        match (
            (listen_addr, ingest_listen_addr),
            database_url,
            pool_size,
            owner_id,
            max_prompt_chars,
            max_running_runs,
            max_page_size,
            ingest_token,
            address,
            namespace,
            prefix,
            reconcile_interval,
            reconcile_min_age,
            (start_timeout, stop_timeout, describe_timeout, drain_timeout),
            (
                connect_attempts,
                connect_delay,
                db_acquire_timeout,
                temporal_connect_timeout,
            ),
        ) {
            (
                (Some(listen_addr), Some(ingest_listen_addr)),
                Some(database_url),
                Some(pool_size),
                Some(owner_id),
                Some(max_prompt_chars),
                Some(max_running_runs),
                Some(max_page_size),
                Some(ingest_token),
                Some(address),
                Some(namespace),
                Some(task_queue_prefix),
                Some(interval),
                Some(min_age),
                (Some(start), Some(stop), Some(describe), Some(drain_timeout)),
                (
                    Some(connect_attempts),
                    Some(connect_delay),
                    Some(db_acquire_timeout),
                    Some(temporal_connect_timeout),
                ),
            ) if err.is_empty() => Ok(Self {
                listen_addr,
                ingest_listen_addr,
                database_url,
                pool_size,
                temporal: TemporalConfig {
                    address,
                    namespace,
                    task_queue_prefix,
                    timeouts: TemporalTimeouts {
                        start,
                        stop,
                        describe,
                    },
                },
                api: ControlApiConfig {
                    owner_id,
                    max_prompt_chars,
                    max_running_runs,
                    max_page_size,
                    ingest_token,
                    cors_allowed_origins,
                },
                reconcile: ReconcileConfig {
                    interval: std::time::Duration::from_secs(interval),
                    min_age: std::time::Duration::from_secs(min_age),
                },
                startup: StartupConfig {
                    connect_attempts,
                    connect_delay,
                    db_acquire_timeout,
                    temporal_connect_timeout,
                },
                drain_timeout,
                invariants,
            }),
            _ => Err(err),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;

    const TOKEN: &str = "ingest-SUPERSECRET-value";

    fn env(extra: &[(&str, &str)]) -> BTreeMap<String, String> {
        let mut m: BTreeMap<String, String> = [
            (ENV_LISTEN_ADDR, "0.0.0.0:8080"),
            (ENV_INGEST_LISTEN_ADDR, "0.0.0.0:8081"),
            (ENV_DATABASE_URL, "postgres://u:p@h:5432/d"),
            (ENV_OWNER_ID, "owner-1"),
            (ENV_MAX_PROMPT_CHARS, "20000"),
            (ENV_MAX_RUNNING_RUNS, "5"),
            (ENV_MAX_PAGE_SIZE, "50"),
            (ENV_INGEST_TOKEN_FILE, "/var/run/ingest/token"),
            (
                ENV_TEMPORAL_ADDRESS,
                "temporal-frontend.platform.svc.cluster.local:7233",
            ),
            (ENV_TEMPORAL_NAMESPACE, "default"),
            (ENV_TASK_QUEUE_PREFIX, "agent-runtime"),
            (ENV_RECONCILE_INTERVAL_SECS, "60"),
            (ENV_RECONCILE_MIN_AGE_SECS, "120"),
            (ENV_START_TIMEOUT_SECS, "10"),
            (ENV_STOP_TIMEOUT_SECS, "11"),
            (ENV_DESCRIBE_TIMEOUT_SECS, "12"),
            (ENV_DRAIN_TIMEOUT_SECS, "9"),
            (ENV_CONNECT_ATTEMPTS, "7"),
            (ENV_CONNECT_DELAY_SECS, "3"),
            (ENV_DB_ACQUIRE_TIMEOUT_SECS, "4"),
            (ENV_TEMPORAL_CONNECT_TIMEOUT_SECS, "6"),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .collect();
        for (k, v) in extra {
            m.insert((*k).to_owned(), (*v).to_owned());
        }
        m
    }

    /// The error of a load that must fail (`ServeConfig` has no `Debug`, so no `expect_err`).
    fn failed(result: Result<ServeConfig, ConfigError>) -> ConfigError {
        match result {
            Err(e) => e,
            Ok(_) => panic!("the configuration must be rejected"),
        }
    }

    fn load(m: &BTreeMap<String, String>, file: &str) -> Result<ServeConfig, ConfigError> {
        ServeConfig::load(|k| m.get(k).cloned(), |_| Ok(file.to_owned()))
    }

    #[test]
    fn valid_config_loads_and_trims_the_token() {
        let c = load(&env(&[]), &format!("{TOKEN}\n")).expect("valid");
        assert_eq!(c.api.ingest_token, TOKEN);
        assert_eq!(c.listen_addr.port(), 8080);
        assert_eq!(c.ingest_listen_addr.port(), 8081);
        assert_eq!(c.api.owner_id, "owner-1");
        assert_eq!(c.api.max_prompt_chars, 20000);
        assert_eq!(c.api.max_running_runs, 5);
        assert_eq!(c.api.max_page_size, 50);
        assert_eq!(c.pool_size, DEFAULT_DB_POOL_SIZE);
        assert_eq!(
            c.temporal.address,
            "http://temporal-frontend.platform.svc.cluster.local:7233"
        );
        assert_eq!(c.temporal.task_queue_prefix, "agent-runtime");
        assert_eq!(c.reconcile.interval, std::time::Duration::from_secs(60));
        assert_eq!(c.reconcile.min_age, std::time::Duration::from_secs(120));
        let secs = std::time::Duration::from_secs;
        assert_eq!(
            c.temporal.timeouts,
            TemporalTimeouts {
                start: secs(10),
                stop: secs(11),
                describe: secs(12),
            }
        );
        assert_eq!(c.drain_timeout, secs(9));
        assert_eq!(
            c.startup,
            StartupConfig {
                connect_attempts: 7,
                connect_delay: secs(3),
                db_acquire_timeout: secs(4),
                temporal_connect_timeout: secs(6),
            }
        );
    }

    /// Spec 002 (data-model.md "InvariantProbe"): optional probe settings with defaults and
    /// checked bounds. Errors name the variable, never the value.
    #[test]
    fn invariant_probe_settings_default_and_have_checked_bounds() {
        let c = load(&env(&[]), TOKEN).expect("valid");
        let secs = std::time::Duration::from_secs;
        assert_eq!(
            c.invariants,
            InvariantConfig {
                interval: secs(DEFAULT_PROBE_INTERVAL_SECS),
                max_run_age: secs(DEFAULT_MAX_RUN_AGE_SECS),
            }
        );
        assert_eq!(c.invariants.interval, secs(300));
        assert_eq!(c.invariants.max_run_age, secs(5400));
        let c = load(
            &env(&[
                (ENV_PROBE_INTERVAL_SECONDS, "60"),
                (ENV_MAX_RUN_AGE_SECONDS, " "),
            ]),
            TOKEN,
        )
        .expect("valid");
        assert_eq!(c.invariants.interval, secs(60));
        assert_eq!(c.invariants.max_run_age, secs(5400));
        for (name, bad) in [
            (ENV_PROBE_INTERVAL_SECONDS, "59"),
            (ENV_PROBE_INTERVAL_SECONDS, "86401"),
            (ENV_PROBE_INTERVAL_SECONDS, "5m"),
            (ENV_MAX_RUN_AGE_SECONDS, "59"),
            (ENV_MAX_RUN_AGE_SECONDS, "604801"),
        ] {
            let e = failed(load(&env(&[(name, bad)]), TOKEN));
            assert_eq!(e.invalid.len(), 1, "{name}={bad}: {e}");
            let text = e.to_string();
            assert!(text.contains(name), "{text}");
            assert!(!text.contains(&format!("={bad}")), "{text}");
        }
    }

    #[test]
    fn reconcile_min_age_must_exceed_the_start_timeout() {
        let e = failed(load(
            &env(&[
                (ENV_START_TIMEOUT_SECS, "30"),
                (ENV_RECONCILE_MIN_AGE_SECS, "30"),
            ]),
            TOKEN,
        ));
        assert_eq!(e.invalid.len(), 1, "{e}");
        assert!(e.to_string().contains(ENV_RECONCILE_MIN_AGE_SECS), "{e}");
        let c = load(
            &env(&[
                (ENV_START_TIMEOUT_SECS, "30"),
                (ENV_RECONCILE_MIN_AGE_SECS, "31"),
            ]),
            TOKEN,
        )
        .expect("valid");
        assert_eq!(c.reconcile.min_age, std::time::Duration::from_secs(31));
    }

    /// T193: each timeout and retry value has checked bounds. Errors name the variable, never
    /// the value.
    #[test]
    fn timeouts_and_retries_have_checked_bounds() {
        let cases: [(&str, &[&str], &[&str]); 8] = [
            (
                ENV_START_TIMEOUT_SECS,
                &["0", "61", "-1", "5s"],
                &["1", "60"],
            ),
            (ENV_STOP_TIMEOUT_SECS, &["0", "61", "x"], &["1", "60"]),
            (ENV_DESCRIBE_TIMEOUT_SECS, &["0", "61", "1.5"], &["1", "60"]),
            (ENV_DRAIN_TIMEOUT_SECS, &["11", "-1", "30"], &["0", "10"]),
            (ENV_CONNECT_ATTEMPTS, &["0", "31", "many"], &["1", "30"]),
            (ENV_CONNECT_DELAY_SECS, &["0", "31"], &["1", "30"]),
            (ENV_DB_ACQUIRE_TIMEOUT_SECS, &["0", "61"], &["1", "60"]),
            (
                ENV_TEMPORAL_CONNECT_TIMEOUT_SECS,
                &["0", "61"],
                &["1", "60"],
            ),
        ];
        for (name, bad, good) in cases {
            for value in bad {
                // A large minimum age keeps the reconcile check out of the start timeout case.
                let m = env(&[(name, value), (ENV_RECONCILE_MIN_AGE_SECS, "1000")]);
                let e = failed(load(&m, TOKEN));
                assert_eq!(e.invalid.len(), 1, "{name}={value}: {e}");
                let text = e.to_string();
                assert!(text.contains(name), "{text}");
                assert!(!text.contains(&format!("={value}")), "{text}");
            }
            for value in good {
                let m = env(&[(name, value), (ENV_RECONCILE_MIN_AGE_SECS, "1000")]);
                assert!(load(&m, TOKEN).is_ok(), "{name}={value}");
            }
        }
    }

    /// T193 (as T164 for agent-runtime): the largest drain time plus the telemetry flush ends
    /// before the kubelet sends SIGKILL (`terminationGracePeriodSeconds` of
    /// `deploy/base/deployment.yaml`).
    #[test]
    fn the_largest_drain_time_fits_the_pod_termination_period() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/deploy/base/deployment.yaml");
        let text = std::fs::read_to_string(path).expect("deployment.yaml");
        let deployment: serde_yaml::Value = serde_yaml::from_str(&text).expect("YAML");
        let termination = deployment["spec"]["template"]["spec"]["terminationGracePeriodSeconds"]
            .as_u64()
            .expect("terminationGracePeriodSeconds");
        assert_eq!(termination, TERMINATION_GRACE_PERIOD_SECONDS);
        let needed = MAX_DRAIN_TIMEOUT_SECS + TELEMETRY_FLUSH.as_secs() + SHUTDOWN_SLACK.as_secs();
        assert!(
            needed <= termination,
            "drain {MAX_DRAIN_TIMEOUT_SECS} s + flush {TELEMETRY_FLUSH:?} + slack {SHUTDOWN_SLACK:?} > {termination} s"
        );
    }

    /// The configuration literals of one overlay: base first, then the overlay (merge).
    fn overlay_literals(overlay: &str) -> BTreeMap<String, String> {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/deploy");
        let mut m = BTreeMap::new();
        for file in [
            format!("{dir}/base/kustomization.yaml"),
            format!("{dir}/overlays/{overlay}/kustomization.yaml"),
        ] {
            let text = std::fs::read_to_string(&file).expect("kustomization.yaml");
            let doc: serde_yaml::Value = serde_yaml::from_str(&text).expect("YAML");
            for generator in doc["configMapGenerator"].as_sequence().expect("generator") {
                if generator["name"].as_str() != Some("control-api-config") {
                    continue;
                }
                for literal in generator["literals"].as_sequence().expect("literals") {
                    let (k, v) = literal
                        .as_str()
                        .and_then(|l| l.split_once('='))
                        .expect("KEY=value literal");
                    m.insert(k.to_owned(), v.to_owned());
                }
            }
        }
        m
    }

    /// Every overlay sets every value the service reads (the database URL comes from the
    /// Deployment), and each value passes its bounds.
    #[test]
    fn every_overlay_holds_a_valid_configuration() {
        for overlay in ["dev", "test", "prod"] {
            let mut m = overlay_literals(overlay);
            m.insert(
                ENV_DATABASE_URL.to_owned(),
                "postgres://u:p@h:5432/d".into(),
            );
            if let Err(e) = load(&m, TOKEN) {
                panic!("overlay {overlay}: {e}");
            }
        }
    }

    #[test]
    fn missing_variables_are_all_listed() {
        let e = failed(ServeConfig::load(|_| None, |_| Ok(TOKEN.to_owned())));
        for n in [
            ENV_LISTEN_ADDR,
            ENV_INGEST_LISTEN_ADDR,
            ENV_DATABASE_URL,
            ENV_OWNER_ID,
            ENV_MAX_PROMPT_CHARS,
            ENV_MAX_RUNNING_RUNS,
            ENV_MAX_PAGE_SIZE,
            ENV_INGEST_TOKEN_FILE,
            ENV_TEMPORAL_ADDRESS,
            ENV_TEMPORAL_NAMESPACE,
            ENV_TASK_QUEUE_PREFIX,
            ENV_RECONCILE_INTERVAL_SECS,
            ENV_RECONCILE_MIN_AGE_SECS,
            ENV_START_TIMEOUT_SECS,
            ENV_STOP_TIMEOUT_SECS,
            ENV_DESCRIBE_TIMEOUT_SECS,
            ENV_DRAIN_TIMEOUT_SECS,
            ENV_CONNECT_ATTEMPTS,
            ENV_CONNECT_DELAY_SECS,
            ENV_DB_ACQUIRE_TIMEOUT_SECS,
            ENV_TEMPORAL_CONNECT_TIMEOUT_SECS,
        ] {
            assert!(e.missing.contains(&n.to_owned()), "{n}");
        }
        assert!(!e.missing.contains(&ENV_DB_POOL_SIZE.to_owned()));
    }

    #[test]
    fn blank_values_count_as_missing() {
        let e = failed(load(&env(&[(ENV_OWNER_ID, "  ")]), TOKEN));
        assert_eq!(e.missing, vec![ENV_OWNER_ID.to_owned()]);
    }

    #[test]
    fn invalid_values_are_named_but_never_printed() {
        let m = env(&[
            (ENV_LISTEN_ADDR, "nope-host"),
            (ENV_MAX_PROMPT_CHARS, "0"),
            (ENV_MAX_RUNNING_RUNS, "x"),
            (ENV_DB_POOL_SIZE, "-1"),
            (ENV_TEMPORAL_ADDRESS, "https://secret-host:7233"),
            (ENV_TASK_QUEUE_PREFIX, "bad prefix!"),
        ]);
        let e = failed(load(&m, TOKEN));
        assert_eq!(e.invalid.len(), 6, "{e}");
        let text = e.to_string();
        for value in ["nope-host", "secret-host", "bad prefix"] {
            assert!(!text.contains(value), "{text}");
        }
    }

    /// T190: the ingest API has its own port, so no edge of the public port reaches it.
    #[test]
    fn the_ingest_api_listens_on_its_own_port() {
        for same in ["0.0.0.0:8080", "127.0.0.1:8080"] {
            let e = failed(load(&env(&[(ENV_INGEST_LISTEN_ADDR, same)]), TOKEN));
            assert_eq!(e.invalid.len(), 1, "{e}");
            assert!(e.to_string().contains(ENV_INGEST_LISTEN_ADDR), "{e}");
        }
        let e = failed(load(&env(&[(ENV_INGEST_LISTEN_ADDR, "nope")]), TOKEN));
        assert_eq!(e.invalid.len(), 1, "{e}");
    }

    #[test]
    fn pool_size_leaves_a_connection_besides_the_shared_listener() {
        let e = failed(load(&env(&[(ENV_DB_POOL_SIZE, "1")]), TOKEN));
        assert_eq!(e.invalid.len(), 1, "{e}");
        assert!(e.to_string().contains(ENV_DB_POOL_SIZE), "{e}");
        let c = load(&env(&[(ENV_DB_POOL_SIZE, "2")]), TOKEN).expect("valid");
        assert_eq!(c.pool_size, MIN_DB_POOL_SIZE);
    }

    #[test]
    fn address_gets_the_http_scheme() {
        let c = load(
            &env(&[(ENV_TEMPORAL_ADDRESS, "http://127.0.0.1:7233/")]),
            TOKEN,
        )
        .expect("valid");
        assert_eq!(c.temporal.address, "http://127.0.0.1:7233");
    }

    #[test]
    fn empty_or_invalid_token_is_rejected_without_the_value() {
        assert!(load(&env(&[]), " \n").is_err());
        let e = failed(load(&env(&[]), &format!("{TOKEN}\nsecond")));
        let text = e.to_string();
        assert!(text.contains(ENV_INGEST_TOKEN_FILE), "{text}");
        assert!(!text.contains("SUPERSECRET"), "{text}");
    }

    #[test]
    fn unreadable_token_file_is_rejected() {
        let m = env(&[]);
        let e = failed(ServeConfig::load(
            |k| m.get(k).cloned(),
            |_| Err(std::io::Error::from(std::io::ErrorKind::NotFound)),
        ));
        assert!(e.to_string().contains("cannot read file"), "{e}");
    }

    /// The migrate Job reads the database URL and the connect retry values only.
    #[test]
    fn migrate_needs_the_database_url_and_the_connect_values() {
        let e = match MigrateConfig::load(|_| None) {
            Err(e) => e,
            Ok(_) => panic!("must fail"),
        };
        assert_eq!(
            e.missing,
            [
                ENV_DATABASE_URL,
                ENV_CONNECT_ATTEMPTS,
                ENV_CONNECT_DELAY_SECS,
                ENV_DB_ACQUIRE_TIMEOUT_SECS,
            ]
        );
        let m = env(&[]);
        let c = match MigrateConfig::load(|k| m.get(k).cloned()) {
            Ok(c) => c,
            Err(e) => panic!("{e}"),
        };
        assert_eq!(c.connect_attempts, 7);
        assert_eq!(c.connect_delay, std::time::Duration::from_secs(3));
        assert_eq!(c.db_acquire_timeout, std::time::Duration::from_secs(4));
        let bad = env(&[(ENV_CONNECT_ATTEMPTS, "0")]);
        assert!(MigrateConfig::load(|k| bad.get(k).cloned()).is_err());
    }

    /// The migrate Job (an ArgoCD PreSync hook, it runs before the ConfigMap exists) sets the
    /// connect values itself, within their bounds.
    #[test]
    fn the_migrate_job_sets_valid_connect_values() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/deploy/base/migrate-job.yaml");
        let text = std::fs::read_to_string(path).expect("migrate-job.yaml");
        let job: serde_yaml::Value = serde_yaml::from_str(&text).expect("YAML");
        let mut m = BTreeMap::new();
        for var in job["spec"]["template"]["spec"]["containers"][0]["env"]
            .as_sequence()
            .expect("env")
        {
            if let (Some(k), Some(v)) = (var["name"].as_str(), var["value"].as_str()) {
                m.insert(k.to_owned(), v.to_owned());
            }
        }
        if let Err(e) = MigrateConfig::load(|k| m.get(k).cloned()) {
            panic!("{e}");
        }
    }

    #[test]
    fn cors_origins_default_to_none_and_parse_a_list() {
        let c = load(&env(&[]), TOKEN).expect("valid");
        assert!(c.api.cors_allowed_origins.is_empty());
        let c = load(
            &env(&[(
                ENV_CORS_ALLOWED_ORIGINS,
                "http://localhost:8081, https://ui.example.com",
            )]),
            TOKEN,
        )
        .expect("valid");
        assert_eq!(
            c.api.cors_allowed_origins,
            ["http://localhost:8081", "https://ui.example.com"]
        );
    }

    #[test]
    fn cors_origins_reject_wildcards_and_paths() {
        for bad in [
            "*",
            "http://localhost:8081/x",
            "localhost:8081",
            "http://h/",
        ] {
            let e = failed(load(&env(&[(ENV_CORS_ALLOWED_ORIGINS, bad)]), TOKEN));
            assert_eq!(e.invalid.len(), 1, "{bad}");
        }
    }

    #[test]
    fn prefix_must_not_end_with_a_dot() {
        assert!(is_valid_prefix("agent-runtime.dev"));
        assert!(!is_valid_prefix("agent-runtime."));
    }
}
