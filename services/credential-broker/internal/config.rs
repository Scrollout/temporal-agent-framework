//! Startup configuration (constitution VIII: all from the environment; no default hosts or names).
//!
//! Errors name variables only. They never hold a value, and never the credential.

use std::fmt;
use std::net::SocketAddr;
use std::time::Duration;

use axum::http::HeaderValue;

use crate::invariants::InvariantConfig;
use crate::sweep::SweepConfig;
use crate::{BrokerConfig, CredentialKind};

pub const ENV_DATABASE_URL: &str = "DATABASE_URL";
/// Model proxy listener: the only broker port that sandboxes may reach (network policy).
pub const ENV_LISTEN_ADDR: &str = "BROKER_LISTEN_ADDR";
/// Token API listener: reachable from agent-runtime only (network policy, T188).
pub const ENV_TOKEN_API_LISTEN_ADDR: &str = "BROKER_TOKEN_API_LISTEN_ADDR";
pub const ENV_UPSTREAM_BASE_URL: &str = "BROKER_UPSTREAM_BASE_URL";
pub const ENV_CREDENTIAL_KIND: &str = "BROKER_CREDENTIAL_KIND";
pub const ENV_CREDENTIAL_FILE: &str = "BROKER_CREDENTIAL_FILE";
pub const ENV_ALLOW_SUBSCRIPTION_TOKEN: &str = "BROKER_ALLOW_SUBSCRIPTION_TOKEN";
pub const ENV_TOKEN_TTL_SECONDS: &str = "BROKER_TOKEN_TTL_SECONDS";
pub const ENV_REQUEST_LIMIT: &str = "BROKER_REQUEST_LIMIT";
pub const ENV_DB_POOL_SIZE: &str = "BROKER_DB_POOL_SIZE";

/// Time between two invariant probes (spec 002, data-model.md `InvariantProbe.interval_seconds`).
/// Optional: default [`DEFAULT_PROBE_INTERVAL_SECS`]. The same default in each environment.
pub const ENV_PROBE_INTERVAL_SECONDS: &str = "INVARIANT_PROBE_INTERVAL_SECONDS";
/// A `pending` audit record older than this is a `P-AUDIT-03` violation (data-model.md
/// `InvariantProbe.max_pending_age_seconds`). Optional: default [`DEFAULT_MAX_PENDING_AGE_SECS`].
pub const ENV_MAX_PENDING_AGE_SECONDS: &str = "INVARIANT_MAX_PENDING_AGE_SECONDS";
/// Default probe interval: 5 min.
pub const DEFAULT_PROBE_INTERVAL_SECS: u64 = 300;
/// Default maximum age of a `pending` audit record: 15 min.
pub const DEFAULT_MAX_PENDING_AGE_SECS: u64 = 900;
/// Time between two audit sweeps (spec 002, T095; `crate::sweep`). Optional: default
/// [`DEFAULT_AUDIT_SWEEP_INTERVAL_SECS`]. The sweep age is the maximum pending age minus this
/// interval minus the sweep deadline ([`SweepConfig::new`]).
pub const ENV_AUDIT_SWEEP_INTERVAL_SECONDS: &str = "BROKER_AUDIT_SWEEP_INTERVAL_SECONDS";
/// Default sweep interval: 1 min.
pub const DEFAULT_AUDIT_SWEEP_INTERVAL_SECS: u64 = 60;
/// Bounds of the sweep interval: 10 s to 1 h.
const AUDIT_SWEEP_INTERVAL_SECS: (u64, u64) = (10, 3_600);
/// Bounds of the probe interval: at least 60 s (contracts/invariant-probe.md), at most 1 day.
const PROBE_INTERVAL_SECS: (u64, u64) = (60, 86_400);
/// Bounds of the maximum pending age: 1 min to 7 days (the SQL argument is an `integer`).
const MAX_PENDING_AGE_SECS: (u64, u64) = (60, 604_800);

/// Pool size when `BROKER_DB_POOL_SIZE` is unset. A tuning value, not a host or a name.
pub const DEFAULT_DB_POOL_SIZE: u32 = 5;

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
        write!(f, "{}", parts.join("; "))
    }
}

impl std::error::Error for ConfigError {}

/// Settings of the `serve` mode.
pub struct ServeConfig {
    /// Model proxy listener.
    pub listen_addr: SocketAddr,
    /// Token API listener. Never equal to `listen_addr`.
    pub token_api_listen_addr: SocketAddr,
    /// Login `<db>_app` (Secret `<svc>-db-app`).
    pub database_url: String,
    pub pool_size: u32,
    pub broker: BrokerConfig,
    /// Invariant probe and dependency health check (spec 002, FR-022).
    pub invariants: InvariantConfig,
    /// Audit sweeper (spec 002, T095; P-AUDIT-03).
    pub sweep: SweepConfig,
}

/// Reads `DATABASE_URL` for the `migrate` mode (login `<db>`, Secret `<svc>-db-migrate`).
pub fn migrate_database_url(
    lookup: impl Fn(&str) -> Option<String>,
) -> Result<String, ConfigError> {
    non_blank(&lookup, ENV_DATABASE_URL).ok_or_else(|| ConfigError {
        missing: vec![ENV_DATABASE_URL.to_owned()],
        invalid: vec![],
    })
}

/// An optional whole number of seconds in `min..=max`; unset or blank gives `default`. The error
/// names the variable and the bounds, never the value.
fn optional_secs(
    lookup: &impl Fn(&str) -> Option<String>,
    name: &str,
    default: u64,
    (min, max): (u64, u64),
    invalid: &mut Vec<String>,
) -> Duration {
    match non_blank(lookup, name).map(|v| v.parse::<u64>()) {
        None => Duration::from_secs(default),
        Some(Ok(n)) if (min..=max).contains(&n) => Duration::from_secs(n),
        Some(_) => {
            invalid.push(format!(
                "{name} must be a whole number of seconds from {min} to {max}"
            ));
            Duration::from_secs(default)
        }
    }
}

fn non_blank(lookup: &impl Fn(&str) -> Option<String>, name: &str) -> Option<String> {
    lookup(name)
        .map(|v| v.trim().to_owned())
        .filter(|v| !v.is_empty())
}

/// Parses the contents of the credential file. The Secret value keeps its trailing newline
/// when it is written with `echo`; trim it. Error text never holds the value.
pub fn parse_credential(raw: &str) -> Result<String, &'static str> {
    let value = raw.trim();
    if value.is_empty() {
        return Err("credential file is empty");
    }
    if HeaderValue::from_str(value).is_err() {
        return Err("credential is not a valid HTTP header value");
    }
    Ok(value.to_owned())
}

/// Documented prefix of a Claude subscription (OAuth) token.
pub const SUBSCRIPTION_TOKEN_PREFIX: &str = "sk-ant-oat";

/// True if the credential has the subscription token prefix, whatever the configured kind.
/// If the subscription allow flag is off, `ServeConfig::load` rejects such a credential
/// (constitution Constraints: test and prod reject subscription credentials).
pub fn is_subscription_token(credential: &str) -> bool {
    credential.starts_with(SUBSCRIPTION_TOKEN_PREFIX)
}

/// True if the credential has the documented prefix of its kind. Used for a warning only:
/// token formats can change, and a wrong prefix must not stop a working credential.
/// Exception: a subscription prefix without the allow flag stops the start (`ServeConfig::load`).
pub fn credential_shape_ok(kind: CredentialKind, credential: &str) -> bool {
    match kind {
        CredentialKind::ApiKey => credential.starts_with("sk-ant-api"),
        CredentialKind::SubscriptionToken => is_subscription_token(credential),
    }
}

impl ServeConfig {
    /// Loads from the process environment and the credential file.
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
        let token_listen = get(ENV_TOKEN_API_LISTEN_ADDR);
        let database_url = get(ENV_DATABASE_URL);
        let upstream = get(ENV_UPSTREAM_BASE_URL);
        let kind = get(ENV_CREDENTIAL_KIND);
        let file = get(ENV_CREDENTIAL_FILE);
        let ttl = get(ENV_TOKEN_TTL_SECONDS);
        let limit = get(ENV_REQUEST_LIMIT);
        let mut invalid = Vec::new();

        let listen_addr = listen.and_then(|v| {
            v.parse::<SocketAddr>()
                .map_err(|_| invalid.push(format!("{ENV_LISTEN_ADDR} is not a host:port address")))
                .ok()
        });
        let token_api_listen_addr = token_listen.and_then(|v| {
            v.parse::<SocketAddr>()
                .map_err(|_| {
                    invalid.push(format!(
                        "{ENV_TOKEN_API_LISTEN_ADDR} is not a host:port address"
                    ))
                })
                .ok()
        });
        // Sandboxes reach the proxy port; the token API must not be served there (T188).
        if listen_addr.is_some_and(|a| token_api_listen_addr.is_some_and(|t| t.port() == a.port()))
        {
            invalid.push(format!(
                "{ENV_TOKEN_API_LISTEN_ADDR} must use another port than {ENV_LISTEN_ADDR}"
            ));
        }
        let kind = kind.and_then(|v| match v.as_str() {
            "api_key" => Some(CredentialKind::ApiKey),
            "subscription_token" => Some(CredentialKind::SubscriptionToken),
            _ => {
                invalid.push(format!(
                    "{ENV_CREDENTIAL_KIND} must be api_key or subscription_token"
                ));
                None
            }
        });
        let ttl = ttl.and_then(|v| match v.parse::<u64>() {
            Ok(s) if s > 0 => Some(Duration::from_secs(s)),
            _ => {
                invalid.push(format!(
                    "{ENV_TOKEN_TTL_SECONDS} must be a positive integer"
                ));
                None
            }
        });
        let limit = limit.and_then(|v| match v.parse::<u32>() {
            Ok(n) if n > 0 => Some(n),
            _ => {
                invalid.push(format!("{ENV_REQUEST_LIMIT} must be a positive integer"));
                None
            }
        });
        let pool_size = match non_blank(&lookup, ENV_DB_POOL_SIZE) {
            None => DEFAULT_DB_POOL_SIZE,
            Some(v) => match v.parse::<u32>() {
                Ok(n) if n > 0 => n,
                _ => {
                    invalid.push(format!("{ENV_DB_POOL_SIZE} must be a positive integer"));
                    DEFAULT_DB_POOL_SIZE
                }
            },
        };
        // Absent = forbidden (data-model.md, "Delegated credential": test and prod reject it).
        let allow_subscription = match non_blank(&lookup, ENV_ALLOW_SUBSCRIPTION_TOKEN).as_deref() {
            None | Some("false") => false,
            Some("true") => true,
            Some(_) => {
                invalid.push(format!(
                    "{ENV_ALLOW_SUBSCRIPTION_TOKEN} must be true or false"
                ));
                false
            }
        };
        if kind == Some(CredentialKind::SubscriptionToken) && !allow_subscription {
            invalid.push(format!(
                "{ENV_CREDENTIAL_KIND}=subscription_token is forbidden in this environment \
                 (set {ENV_ALLOW_SUBSCRIPTION_TOKEN}=true in dev only)"
            ));
        }
        let credential = file.and_then(|path| match read_file(&path) {
            Ok(raw) => parse_credential(&raw)
                .map_err(|why| invalid.push(format!("{ENV_CREDENTIAL_FILE}: {why}")))
                .ok(),
            Err(e) => {
                invalid.push(format!(
                    "{ENV_CREDENTIAL_FILE}: cannot read file ({})",
                    e.kind()
                ));
                None
            }
        });
        // The configured kind is not enough: a subscription token under `api_key` is still one.
        if !allow_subscription && credential.as_deref().is_some_and(is_subscription_token) {
            invalid.push(format!(
                "{ENV_CREDENTIAL_FILE}: the credential is a subscription token, forbidden in this \
                 environment (set {ENV_ALLOW_SUBSCRIPTION_TOKEN}=true in dev only)"
            ));
        }
        let invariants = InvariantConfig {
            interval: optional_secs(
                &lookup,
                ENV_PROBE_INTERVAL_SECONDS,
                DEFAULT_PROBE_INTERVAL_SECS,
                PROBE_INTERVAL_SECS,
                &mut invalid,
            ),
            max_pending_age: optional_secs(
                &lookup,
                ENV_MAX_PENDING_AGE_SECONDS,
                DEFAULT_MAX_PENDING_AGE_SECS,
                MAX_PENDING_AGE_SECS,
                &mut invalid,
            ),
        };
        let sweep_interval = optional_secs(
            &lookup,
            ENV_AUDIT_SWEEP_INTERVAL_SECONDS,
            DEFAULT_AUDIT_SWEEP_INTERVAL_SECS,
            AUDIT_SWEEP_INTERVAL_SECS,
            &mut invalid,
        );
        let sweep = SweepConfig::new(invariants.max_pending_age, sweep_interval);
        if sweep.is_none() {
            invalid.push(format!(
                "{ENV_MAX_PENDING_AGE_SECONDS} minus {ENV_AUDIT_SWEEP_INTERVAL_SECONDS} minus {} s \
                 must be at least {} s, the longest wait of a live request",
                crate::sweep::SWEEP_DEADLINE.as_secs(),
                crate::proxy::LONGEST_PENDING_USE.as_secs()
            ));
        }
        err.invalid = invalid;
        if !err.is_empty() {
            return Err(err);
        }
        // All present when `err` is empty.
        Ok(Self {
            listen_addr: listen_addr.expect("checked"),
            token_api_listen_addr: token_api_listen_addr.expect("checked"),
            database_url: database_url.expect("checked"),
            pool_size,
            broker: BrokerConfig {
                upstream_base_url: upstream.expect("checked"),
                credential: credential.expect("checked"),
                credential_kind: kind.expect("checked"),
                token_ttl: ttl.expect("checked"),
                request_limit: limit.expect("checked"),
            },
            invariants,
            sweep: sweep.expect("checked"),
        })
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;

    const SECRET: &str = "sk-ant-api03-SUPERSECRETVALUE";

    fn env(extra: &[(&str, &str)]) -> BTreeMap<String, String> {
        let mut m: BTreeMap<String, String> = [
            (ENV_LISTEN_ADDR, "0.0.0.0:8080"),
            (ENV_TOKEN_API_LISTEN_ADDR, "0.0.0.0:8081"),
            (ENV_DATABASE_URL, "postgres://u:p@h:5432/d"),
            (ENV_UPSTREAM_BASE_URL, "https://up.example"),
            (ENV_CREDENTIAL_KIND, "api_key"),
            (ENV_CREDENTIAL_FILE, "/secret/key"),
            (ENV_TOKEN_TTL_SECONDS, "3600"),
            (ENV_REQUEST_LIMIT, "100"),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .collect();
        for (k, v) in extra {
            m.insert((*k).to_owned(), (*v).to_owned());
        }
        m
    }

    fn load(m: &BTreeMap<String, String>, file: &str) -> Result<ServeConfig, ConfigError> {
        ServeConfig::load(|k| m.get(k).cloned(), |_| Ok(file.to_owned()))
    }

    /// Spec 002 (data-model.md "InvariantProbe"): optional probe settings with defaults and
    /// checked bounds. Errors name the variable, never the value.
    #[test]
    fn invariant_probe_settings_default_and_have_checked_bounds() {
        let secs = Duration::from_secs;
        let c = load(&env(&[]), SECRET).ok().unwrap();
        assert_eq!(
            c.invariants,
            InvariantConfig {
                interval: secs(300),
                max_pending_age: secs(900),
            }
        );
        let c = load(
            &env(&[
                (ENV_PROBE_INTERVAL_SECONDS, "60"),
                (ENV_MAX_PENDING_AGE_SECONDS, "1800"),
            ]),
            SECRET,
        )
        .ok()
        .unwrap();
        assert_eq!(c.invariants.interval, secs(60));
        assert_eq!(c.invariants.max_pending_age, secs(1800));
        for (name, bad) in [
            (ENV_PROBE_INTERVAL_SECONDS, "59"),
            (ENV_PROBE_INTERVAL_SECONDS, "86401"),
            (ENV_PROBE_INTERVAL_SECONDS, "x"),
            (ENV_MAX_PENDING_AGE_SECONDS, "0"),
            (ENV_MAX_PENDING_AGE_SECONDS, "604801"),
        ] {
            let Err(e) = load(&env(&[(name, bad)]), SECRET) else {
                panic!("{name}={bad} must be rejected");
            };
            assert_eq!(e.invalid.len(), 1, "{name}={bad}: {e}");
            let text = e.to_string();
            assert!(text.contains(name), "{text}");
            assert!(!text.contains(&format!("={bad}")), "{text}");
        }
    }

    /// Spec 002, T095 (P-AUDIT-03): the sweep interval is optional with a default; the sweep age
    /// is the maximum pending age minus the interval and the sweep deadline, and it stays above
    /// the longest wait of a live request.
    #[test]
    fn audit_sweep_settings_default_and_keep_live_requests() {
        let secs = Duration::from_secs;
        let c = load(&env(&[]), SECRET).ok().unwrap();
        assert_eq!(c.sweep.interval, secs(DEFAULT_AUDIT_SWEEP_INTERVAL_SECS));
        assert_eq!(c.sweep.interval, secs(60));
        assert_eq!(c.sweep.min_age, secs(900 - 60 - 5));
        let c = load(
            &env(&[
                (ENV_AUDIT_SWEEP_INTERVAL_SECONDS, "300"),
                (ENV_MAX_PENDING_AGE_SECONDS, "1800"),
            ]),
            SECRET,
        )
        .ok()
        .unwrap();
        assert_eq!(c.sweep.interval, secs(300));
        assert_eq!(c.sweep.min_age, secs(1800 - 300 - 5));
        for bad in ["9", "3601", "x"] {
            let Err(e) = load(&env(&[(ENV_AUDIT_SWEEP_INTERVAL_SECONDS, bad)]), SECRET) else {
                panic!("{ENV_AUDIT_SWEEP_INTERVAL_SECONDS}={bad} must be rejected");
            };
            assert_eq!(e.invalid.len(), 1, "{bad}: {e}");
            assert!(e.to_string().contains(ENV_AUDIT_SWEEP_INTERVAL_SECONDS));
        }
        // A sweep age below the longest wait of a live request (310 s) would end live records.
        for (age, interval) in [("60", "10"), ("374", "60"), ("900", "600")] {
            let Err(e) = load(
                &env(&[
                    (ENV_MAX_PENDING_AGE_SECONDS, age),
                    (ENV_AUDIT_SWEEP_INTERVAL_SECONDS, interval),
                ]),
                SECRET,
            ) else {
                panic!("max pending age {age} with sweep interval {interval} must be rejected");
            };
            let text = e.to_string();
            assert!(text.contains(ENV_MAX_PENDING_AGE_SECONDS), "{text}");
            assert!(text.contains(ENV_AUDIT_SWEEP_INTERVAL_SECONDS), "{text}");
            assert!(!text.contains(&format!("={age}")), "{text}");
        }
        let c = load(&env(&[(ENV_MAX_PENDING_AGE_SECONDS, "375")]), SECRET)
            .ok()
            .unwrap();
        assert_eq!(c.sweep.min_age, secs(310));
    }

    #[test]
    fn valid_config_loads_and_trims_the_file() {
        let c = load(&env(&[]), &format!("{SECRET}\n")).ok().unwrap();
        assert_eq!(c.broker.credential, SECRET);
        assert_eq!(c.listen_addr.port(), 8080);
        assert_eq!(c.token_api_listen_addr.port(), 8081);
        assert_eq!(c.pool_size, DEFAULT_DB_POOL_SIZE);
        assert_eq!(c.broker.request_limit, 100);
    }

    #[test]
    fn zero_is_not_a_positive_integer() {
        // Boundaries from mutation testing (cargo-mutants): 0 is invalid, 1 is the smallest value.
        for name in [ENV_TOKEN_TTL_SECONDS, ENV_REQUEST_LIMIT, ENV_DB_POOL_SIZE] {
            let e = load(&env(&[(name, "0")]), SECRET).err().unwrap();
            assert!(e.missing.is_empty(), "{name}");
            assert!(
                e.invalid.iter().any(|m| m.starts_with(name)),
                "{name}: {:?}",
                e.invalid
            );
            let text = e.to_string();
            assert!(text.contains(name), "{name}: {text}");
            assert!(!text.contains("missing"), "{name}: {text}");
            assert!(load(&env(&[(name, "1")]), SECRET).is_ok(), "{name}");
        }
    }

    #[test]
    fn missing_variables_are_all_listed() {
        let e = ServeConfig::load(|_| None, |_| Ok(SECRET.to_owned()))
            .err()
            .unwrap();
        for n in [
            ENV_LISTEN_ADDR,
            ENV_TOKEN_API_LISTEN_ADDR,
            ENV_DATABASE_URL,
            ENV_UPSTREAM_BASE_URL,
            ENV_CREDENTIAL_KIND,
            ENV_CREDENTIAL_FILE,
            ENV_TOKEN_TTL_SECONDS,
            ENV_REQUEST_LIMIT,
        ] {
            assert!(e.missing.contains(&n.to_owned()), "{n}");
        }
    }

    #[test]
    fn subscription_token_is_forbidden_by_default() {
        let m = env(&[(ENV_CREDENTIAL_KIND, "subscription_token")]);
        let e = load(&m, "sk-ant-oat01-x").err().unwrap();
        assert!(e.to_string().contains("forbidden"));
    }

    #[test]
    fn subscription_token_is_forbidden_when_flag_is_false() {
        let m = env(&[
            (ENV_CREDENTIAL_KIND, "subscription_token"),
            (ENV_ALLOW_SUBSCRIPTION_TOKEN, "false"),
        ]);
        assert!(load(&m, "sk-ant-oat01-x").is_err());
    }

    #[test]
    fn subscription_token_is_allowed_when_flag_is_true() {
        let m = env(&[
            (ENV_CREDENTIAL_KIND, "subscription_token"),
            (ENV_ALLOW_SUBSCRIPTION_TOKEN, "true"),
        ]);
        let c = load(&m, "sk-ant-oat01-x\n").ok().unwrap();
        assert_eq!(c.broker.credential_kind, CredentialKind::SubscriptionToken);
    }

    #[test]
    fn subscription_prefix_is_rejected_under_api_key_kind_without_the_value() {
        for extra in [&[][..], &[(ENV_ALLOW_SUBSCRIPTION_TOKEN, "false")][..]] {
            let e = load(&env(extra), "sk-ant-oat01-SUPERSECRETVALUE\n")
                .err()
                .unwrap();
            assert!(e.to_string().contains("subscription"), "{e}");
            assert!(e.to_string().contains(ENV_CREDENTIAL_FILE), "{e}");
            assert!(!e.to_string().contains("SUPERSECRET"));
        }
    }

    #[test]
    fn subscription_prefix_under_api_key_kind_loads_when_flag_is_true() {
        // Dev only: the flag allows the subscription; the kind mismatch stays a warning.
        let m = env(&[(ENV_ALLOW_SUBSCRIPTION_TOKEN, "true")]);
        assert!(load(&m, "sk-ant-oat01-x").is_ok());
    }

    #[test]
    fn other_prefix_mismatch_still_loads() {
        // A warning at startup only (credential_shape_ok); token formats can change.
        assert!(load(&env(&[]), "some-other-key").is_ok());
    }

    #[test]
    fn api_key_ignores_the_flag() {
        assert!(load(&env(&[(ENV_ALLOW_SUBSCRIPTION_TOKEN, "true")]), SECRET).is_ok());
    }

    #[test]
    fn invalid_flag_and_kind_are_rejected() {
        assert!(load(&env(&[(ENV_ALLOW_SUBSCRIPTION_TOKEN, "yes")]), SECRET).is_err());
        assert!(load(&env(&[(ENV_CREDENTIAL_KIND, "oauth")]), SECRET).is_err());
    }

    #[test]
    fn empty_or_invalid_credential_is_rejected_without_the_value() {
        assert!(load(&env(&[]), " \n").is_err());
        let bad = format!("{SECRET}\nsecond-line");
        let e = load(&env(&[]), &bad).err().unwrap();
        assert!(!e.to_string().contains("SUPERSECRET"));
        assert!(e.to_string().contains(ENV_CREDENTIAL_FILE));
    }

    #[test]
    fn unreadable_file_is_rejected() {
        let m = env(&[]);
        let e = ServeConfig::load(
            |k| m.get(k).cloned(),
            |_| Err(std::io::Error::from(std::io::ErrorKind::NotFound)),
        )
        .err()
        .unwrap();
        assert!(e.to_string().contains("cannot read file"));
    }

    #[test]
    fn invalid_numbers_and_addr_are_rejected_without_values() {
        let m = env(&[
            (ENV_LISTEN_ADDR, "nope-host"),
            (ENV_TOKEN_TTL_SECONDS, "0"),
            (ENV_REQUEST_LIMIT, "x"),
            (ENV_DB_POOL_SIZE, "-1"),
        ]);
        let e = load(&m, SECRET).err().unwrap();
        assert_eq!(e.invalid.len(), 4);
        assert!(!e.to_string().contains("nope-host"));
    }

    #[test]
    fn token_api_needs_its_own_valid_address() {
        // T188: the token API never shares the model proxy listener.
        let m = env(&[(ENV_TOKEN_API_LISTEN_ADDR, "0.0.0.0:8080")]);
        let e = load(&m, SECRET).err().unwrap();
        assert!(e.to_string().contains(ENV_TOKEN_API_LISTEN_ADDR), "{e}");
        assert!(e.to_string().contains(ENV_LISTEN_ADDR), "{e}");
        let m = env(&[(ENV_TOKEN_API_LISTEN_ADDR, "nope-host")]);
        let e = load(&m, SECRET).err().unwrap();
        assert_eq!(e.invalid.len(), 1);
        assert!(!e.to_string().contains("nope-host"));
    }

    /// `configMapGenerator` literals of one kustomization file.
    fn literals(rel: &str) -> BTreeMap<String, String> {
        let path = format!(
            "{}/deploy/{rel}/kustomization.yaml",
            env!("CARGO_MANIFEST_DIR")
        );
        let text = std::fs::read_to_string(&path).expect("kustomization");
        let doc: serde_yaml::Value = serde_yaml::from_str(&text).expect("YAML");
        doc["configMapGenerator"]
            .as_sequence()
            .expect("configMapGenerator")
            .iter()
            .flat_map(|g| g["literals"].as_sequence().cloned().unwrap_or_default())
            .filter_map(|l| {
                let (k, v) = l.as_str()?.split_once('=')?;
                Some((k.trim().to_owned(), v.trim().to_owned()))
            })
            .collect()
    }

    /// `containerPort` of the named port in base/deployment.yaml.
    fn container_port(name: &str) -> u16 {
        let path = format!("{}/deploy/base/deployment.yaml", env!("CARGO_MANIFEST_DIR"));
        let doc: serde_yaml::Value =
            serde_yaml::from_str(&std::fs::read_to_string(path).expect("deployment"))
                .expect("YAML");
        doc["spec"]["template"]["spec"]["containers"][0]["ports"]
            .as_sequence()
            .expect("ports")
            .iter()
            .find(|p| p["name"] == name)
            .and_then(|p| p["containerPort"].as_u64())
            .unwrap_or_else(|| panic!("no containerPort {name}")) as u16
    }

    /// T188: each overlay gives the token API its own port, and both listen ports match the
    /// Deployment ports that the network policy names.
    #[test]
    fn every_overlay_serves_the_token_api_on_its_own_port() {
        let base = literals("base");
        for overlay in ["dev", "test", "prod"] {
            let rel = format!("overlays/{overlay}");
            let mut m = env(&[]);
            m.remove(ENV_TOKEN_API_LISTEN_ADDR);
            m.remove(ENV_LISTEN_ADDR);
            m.extend(base.clone());
            m.extend(literals(&rel));
            m.insert(ENV_ALLOW_SUBSCRIPTION_TOKEN.to_owned(), "true".to_owned());
            let c = load(&m, SECRET).unwrap_or_else(|e| panic!("{overlay}: {e}"));
            assert_eq!(c.listen_addr.port(), container_port("http"), "{overlay}");
            assert_eq!(
                c.token_api_listen_addr.port(),
                container_port("token-api"),
                "{overlay}"
            );
        }
    }

    #[test]
    fn migrate_needs_only_the_database_url() {
        assert_eq!(
            migrate_database_url(|_| None).err().unwrap().missing,
            vec![ENV_DATABASE_URL.to_owned()]
        );
        assert!(migrate_database_url(|_| Some("postgres://x".into())).is_ok());
    }

    #[test]
    fn shape_check() {
        assert!(credential_shape_ok(CredentialKind::ApiKey, SECRET));
        assert!(!credential_shape_ok(
            CredentialKind::ApiKey,
            "sk-ant-oat01-x"
        ));
        assert!(credential_shape_ok(
            CredentialKind::SubscriptionToken,
            "sk-ant-oat01-x"
        ));
    }
}
