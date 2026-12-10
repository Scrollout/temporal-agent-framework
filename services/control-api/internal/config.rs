//! Startup configuration (T055; constitution VIII: all from the environment, no default hosts or
//! names).
//!
//! Errors name variables only. They never hold a value, and never the ingest credential.

use std::fmt;
use std::net::SocketAddr;

use crate::ControlApiConfig;
use crate::reconcile::ReconcileConfig;
use crate::temporal::START_TIMEOUT;

pub const ENV_DATABASE_URL: &str = "DATABASE_URL";
pub const ENV_LISTEN_ADDR: &str = "CONTROL_API_LISTEN_ADDR";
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
}

/// Settings of the `serve` mode. No `Debug`: holds the database URL and the ingest credential.
pub struct ServeConfig {
    pub listen_addr: SocketAddr,
    /// Login `control_api_app` (Secret `control-api-db-app`), never the migration login.
    pub database_url: String,
    pub pool_size: u32,
    pub temporal: TemporalConfig,
    pub api: ControlApiConfig,
    /// Run reconciler (T121).
    pub reconcile: ReconcileConfig,
}

/// Reads `DATABASE_URL` for the `migrate` mode (login `control_api`, Secret
/// `control-api-db-migrate`).
pub fn migrate_database_url(
    lookup: impl Fn(&str) -> Option<String>,
) -> Result<String, ConfigError> {
    non_blank(&lookup, ENV_DATABASE_URL).ok_or_else(|| ConfigError {
        missing: vec![ENV_DATABASE_URL.to_owned()],
        invalid: vec![],
    })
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
        let mut invalid = Vec::new();

        let listen_addr = listen.and_then(|v| {
            v.parse::<SocketAddr>()
                .map_err(|_| invalid.push(format!("{ENV_LISTEN_ADDR} is not a host:port address")))
                .ok()
        });
        let max_prompt_chars = positive::<usize>(max_prompt, ENV_MAX_PROMPT_CHARS, &mut invalid);
        let max_running_runs = positive::<u32>(max_running, ENV_MAX_RUNNING_RUNS, &mut invalid);
        let max_page_size = positive::<u32>(max_page, ENV_MAX_PAGE_SIZE, &mut invalid);
        let reconcile_interval = positive::<u64>(
            reconcile_interval,
            ENV_RECONCILE_INTERVAL_SECS,
            &mut invalid,
        );
        // The minimum age MUST exceed the start timeout: a start in progress is never raced.
        let reconcile_min_age =
            positive::<u64>(reconcile_min_age, ENV_RECONCILE_MIN_AGE_SECS, &mut invalid).and_then(
                |secs| {
                    if secs > START_TIMEOUT.as_secs() {
                        Some(secs)
                    } else {
                        invalid.push(format!(
                            "{ENV_RECONCILE_MIN_AGE_SECS} must be greater than the workflow start timeout ({} s)",
                            START_TIMEOUT.as_secs()
                        ));
                        None
                    }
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
        err.invalid = invalid;

        match (
            listen_addr,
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
        ) {
            (
                Some(listen_addr),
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
            ) if err.is_empty() => Ok(Self {
                listen_addr,
                database_url,
                pool_size,
                temporal: TemporalConfig {
                    address,
                    namespace,
                    task_queue_prefix,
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
    }

    #[test]
    fn reconcile_min_age_must_exceed_the_start_timeout() {
        let at_timeout = START_TIMEOUT.as_secs().to_string();
        let e = failed(load(
            &env(&[(ENV_RECONCILE_MIN_AGE_SECS, at_timeout.as_str())]),
            TOKEN,
        ));
        assert_eq!(e.invalid.len(), 1, "{e}");
        assert!(e.to_string().contains(ENV_RECONCILE_MIN_AGE_SECS), "{e}");
    }

    #[test]
    fn missing_variables_are_all_listed() {
        let e = failed(ServeConfig::load(|_| None, |_| Ok(TOKEN.to_owned())));
        for n in [
            ENV_LISTEN_ADDR,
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

    #[test]
    fn migrate_needs_only_the_database_url() {
        assert_eq!(
            migrate_database_url(|_| None).expect_err("error").missing,
            vec![ENV_DATABASE_URL.to_owned()]
        );
        assert!(migrate_database_url(|_| Some("postgres://x".into())).is_ok());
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
