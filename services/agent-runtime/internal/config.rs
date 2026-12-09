//! Worker configuration (T043): Temporal connection, task queue, token activities, sandbox, and
//! telemetry. Everything comes from the environment. There are no default hosts or names.
//!
//! Errors list every missing or invalid variable name together and never print a value.
use std::fmt;

use crate::activities::sandbox::ExecuteConfig;
use crate::activities::token::{ENV_SANDBOX_NAMESPACE, TokenConfig};
use crate::sandbox::pod::SandboxConfig;

/// Required: address of the Temporal frontend, `host:port` or `http://host:port`.
pub const ENV_TEMPORAL_ADDRESS: &str = "AGENT_RUNTIME_TEMPORAL_ADDRESS";
/// Required: Temporal namespace of the worker.
pub const ENV_TEMPORAL_NAMESPACE: &str = "AGENT_RUNTIME_TEMPORAL_NAMESPACE";
/// Required: task queue prefix. The worker polls `<prefix>.runs` (contract section 1).
pub const ENV_TASK_QUEUE_PREFIX: &str = "AGENT_RUNTIME_TASK_QUEUE_PREFIX";
/// Suffix of the task queue name.
pub const TASK_QUEUE_SUFFIX: &str = "runs";

/// Temporal part of the worker settings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TemporalConfig {
    /// Frontend URL, always with the `http` scheme (in-cluster traffic, no TLS).
    pub address: String,
    pub namespace: String,
    pub task_queue_prefix: String,
}

impl TemporalConfig {
    /// The task queue of the run workflow: `<prefix>.runs`.
    pub fn task_queue(&self) -> String {
        task_queue_name(&self.task_queue_prefix)
    }
}

/// Builds the task queue name from the prefix (contract section 1).
pub fn task_queue_name(prefix: &str) -> String {
    format!("{prefix}.{TASK_QUEUE_SUFFIX}")
}

/// All settings of the worker process.
#[derive(Debug, Clone)]
pub struct WorkerSettings {
    pub temporal: TemporalConfig,
    pub token: TokenConfig,
    pub sandbox: SandboxConfig,
    /// Sandbox follow and ingest settings (`executeInSandbox`, `reportState`).
    pub execute: ExecuteConfig,
    pub telemetry: telemetry::Config,
}

/// Configuration error: names and fixed reasons only, never values.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct SettingsError {
    pub missing: Vec<String>,
    pub invalid: Vec<String>,
}

impl fmt::Display for SettingsError {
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

impl std::error::Error for SettingsError {}

impl TemporalConfig {
    fn from_lookup(
        get: &impl Fn(&str) -> Option<String>,
        error: &mut SettingsError,
    ) -> Option<Self> {
        let address = get(ENV_TEMPORAL_ADDRESS);
        let namespace = get(ENV_TEMPORAL_NAMESPACE);
        let prefix = get(ENV_TASK_QUEUE_PREFIX);
        for (name, value) in [
            (ENV_TEMPORAL_ADDRESS, &address),
            (ENV_TEMPORAL_NAMESPACE, &namespace),
            (ENV_TASK_QUEUE_PREFIX, &prefix),
        ] {
            if value.is_none() {
                error.missing.push(name.to_owned());
            }
        }
        let mut ok = true;
        let address = address.and_then(|a| match normalize_address(&a) {
            Some(url) => Some(url),
            None => {
                error.invalid.push(format!(
                    "{ENV_TEMPORAL_ADDRESS} must be host:port or an http://host:port URL"
                ));
                ok = false;
                None
            }
        });
        if let Some(p) = &prefix
            && !is_valid_prefix(p)
        {
            error.invalid.push(format!(
                "{ENV_TASK_QUEUE_PREFIX} must hold letters, digits, '-', '_' or '.' and not end with '.'"
            ));
            ok = false;
        }
        match (address, namespace, prefix) {
            (Some(address), Some(namespace), Some(task_queue_prefix)) if ok => Some(Self {
                address,
                namespace,
                task_queue_prefix,
            }),
            _ => None,
        }
    }
}

/// `host:port` or `http://host[:port]` becomes an `http://` URL. Anything else is rejected.
fn normalize_address(raw: &str) -> Option<String> {
    let candidate = if raw.contains("://") {
        raw.to_owned()
    } else {
        format!("http://{raw}")
    };
    let url = reqwest::Url::parse(&candidate).ok()?;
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

impl WorkerSettings {
    /// Reads the process environment and the ingest credential file.
    pub fn from_env() -> Result<Self, SettingsError> {
        Self::from_sources(
            |name| std::env::var(name).ok(),
            |path| std::fs::read_to_string(path),
        )
    }

    /// Same as [`from_env`](Self::from_env) with an injected lookup and no readable files
    /// (tests). Blank counts as unset.
    pub fn from_lookup(lookup: impl Fn(&str) -> Option<String>) -> Result<Self, SettingsError> {
        Self::from_sources(lookup, |_| {
            Err(std::io::Error::from(std::io::ErrorKind::NotFound))
        })
    }

    /// Same as [`from_env`](Self::from_env) with an injected lookup and file reader (tests).
    pub fn from_sources(
        lookup: impl Fn(&str) -> Option<String>,
        read_file: impl Fn(&str) -> std::io::Result<String>,
    ) -> Result<Self, SettingsError> {
        let get = |name: &str| {
            lookup(name)
                .map(|v| v.trim().to_owned())
                .filter(|v| !v.is_empty())
        };
        let mut error = SettingsError::default();
        let temporal = TemporalConfig::from_lookup(&get, &mut error);
        let token = TokenConfig::from_lookup(&lookup);
        let sandbox = SandboxConfig::from_lookup(&lookup);
        let execute = ExecuteConfig::from_lookup(&lookup, read_file);
        let telemetry = telemetry::Config::from_lookup(&lookup);

        if let Err(e) = &token {
            // The sandbox config requires the namespace too and reports it itself.
            error.missing.extend(
                e.missing
                    .iter()
                    .filter(|n| *n != ENV_SANDBOX_NAMESPACE)
                    .cloned(),
            );
            error.invalid.extend(e.invalid.iter().cloned());
        }
        if let Err(e) = &sandbox {
            error.invalid.push(e.to_string());
        }
        if let Err(e) = &execute {
            error.missing.extend(e.missing.iter().cloned());
            error.invalid.extend(e.invalid.iter().cloned());
        }
        if let Err(telemetry::ConfigError::Missing(names)) = &telemetry {
            error.missing.extend(names.iter().cloned());
        }
        match (temporal, token, sandbox, execute, telemetry) {
            (Some(temporal), Ok(token), Ok(sandbox), Ok(execute), Ok(telemetry)) => Ok(Self {
                temporal,
                token,
                sandbox,
                execute,
                telemetry,
            }),
            _ => Err(error),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    const DIGEST: &str = "registry.invalid/runner@sha256:0000000000000000000000000000000000000000000000000000000000000000";

    fn full() -> HashMap<&'static str, String> {
        [
            (
                ENV_TEMPORAL_ADDRESS,
                "temporal-frontend.platform.svc.cluster.local:7233",
            ),
            (ENV_TEMPORAL_NAMESPACE, "default"),
            (ENV_TASK_QUEUE_PREFIX, "agent-runtime"),
            ("AGENT_RUNTIME_BROKER_URL", "http://broker.invalid:8080"),
            ("AGENT_RUNTIME_SANDBOX_NAMESPACE", "agents-sandbox"),
            ("AGENT_RUNTIME_SANDBOX_IMAGE", DIGEST),
            ("AGENT_RUNTIME_SANDBOX_RUNTIME_CLASS", "kata"),
            ("AGENT_RUNTIME_SANDBOX_CPU_REQUEST", "250m"),
            ("AGENT_RUNTIME_SANDBOX_CPU_LIMIT", "1"),
            ("AGENT_RUNTIME_SANDBOX_MEMORY_REQUEST", "256Mi"),
            ("AGENT_RUNTIME_SANDBOX_MEMORY_LIMIT", "512Mi"),
            (
                "AGENT_RUNTIME_SANDBOX_BROKER_URL",
                "http://broker.invalid:8080",
            ),
            ("AGENT_RUNTIME_RUNNER_MODEL", "model-x"),
            ("AGENT_RUNTIME_RUNNER_BACKEND", "messages_api"),
            (
                "AGENT_RUNTIME_INGEST_URL",
                "http://control-api.invalid:8080",
            ),
            ("AGENT_RUNTIME_INGEST_TOKEN_FILE", "/var/run/ingest/token"),
            ("TELEMETRY_SERVICE_NAME", "agent-runtime"),
            ("TELEMETRY_OTLP_ENDPOINT", "http://otel.invalid:4318"),
        ]
        .into_iter()
        .map(|(k, v)| (k, v.to_owned()))
        .collect()
    }

    fn parse(env: &HashMap<&'static str, String>) -> Result<WorkerSettings, SettingsError> {
        WorkerSettings::from_sources(|n| env.get(n).cloned(), |_| Ok("ingest-token".to_owned()))
    }

    #[test]
    fn task_queue_is_prefix_dot_runs() {
        assert_eq!(
            task_queue_name("agent-runtime-dev"),
            "agent-runtime-dev.runs"
        );
        let s = parse(&full()).expect("valid settings");
        assert_eq!(s.temporal.task_queue(), "agent-runtime.runs");
    }

    #[test]
    fn address_gets_the_http_scheme() {
        let s = parse(&full()).unwrap();
        assert_eq!(
            s.temporal.address,
            "http://temporal-frontend.platform.svc.cluster.local:7233"
        );
        let mut env = full();
        env.insert(ENV_TEMPORAL_ADDRESS, "http://127.0.0.1:7233/".to_owned());
        assert_eq!(
            parse(&env).unwrap().temporal.address,
            "http://127.0.0.1:7233"
        );
    }

    #[test]
    fn empty_environment_lists_every_missing_name_once() {
        let err = WorkerSettings::from_lookup(|_| None).unwrap_err();
        for name in [
            ENV_TEMPORAL_ADDRESS,
            ENV_TEMPORAL_NAMESPACE,
            ENV_TASK_QUEUE_PREFIX,
            "AGENT_RUNTIME_BROKER_URL",
            "AGENT_RUNTIME_INGEST_URL",
            "AGENT_RUNTIME_INGEST_TOKEN_FILE",
            "TELEMETRY_SERVICE_NAME",
            "TELEMETRY_OTLP_ENDPOINT",
        ] {
            assert!(err.missing.iter().any(|n| n == name), "{name} not listed");
        }
        let text = err.to_string();
        assert!(text.contains("AGENT_RUNTIME_SANDBOX_IMAGE"), "{text}");
        assert!(text.contains("AGENT_RUNTIME_SANDBOX_NAMESPACE"), "{text}");
        assert_eq!(text.matches("AGENT_RUNTIME_SANDBOX_NAMESPACE").count(), 1);
    }

    #[test]
    fn blank_values_count_as_missing() {
        let mut env = full();
        env.insert(ENV_TEMPORAL_NAMESPACE, "   ".to_owned());
        let err = parse(&env).unwrap_err();
        assert_eq!(err.missing, vec![ENV_TEMPORAL_NAMESPACE.to_owned()]);
    }

    #[test]
    fn invalid_values_are_named_but_never_printed() {
        let mut env = full();
        env.insert(ENV_TEMPORAL_ADDRESS, "https://secret-host:7233".to_owned());
        env.insert(ENV_TASK_QUEUE_PREFIX, "bad prefix!".to_owned());
        let err = parse(&env).unwrap_err();
        let text = err.to_string();
        assert!(text.contains(ENV_TEMPORAL_ADDRESS), "{text}");
        assert!(text.contains(ENV_TASK_QUEUE_PREFIX), "{text}");
        assert!(!text.contains("secret-host"), "{text}");
        assert!(!text.contains("bad prefix"), "{text}");
    }

    #[test]
    fn prefix_must_not_end_with_a_dot() {
        assert!(is_valid_prefix("agent-runtime.dev"));
        assert!(!is_valid_prefix("agent-runtime."));
        assert!(!is_valid_prefix(""));
    }
}
