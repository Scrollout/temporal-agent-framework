//! Pure sandbox pod-spec builder. No cluster access: input is configuration plus a run request,
//! output is a typed `Pod`.
//!
//! The interface is fixed by `tests/integration/sandbox_pod.rs` (T041). Pod create, get and delete
//! belong to the cluster adapter (T054), not to this module.
use std::collections::BTreeMap;
use std::fmt;

use k8s_openapi::api::core::v1::{
    Capabilities, Container, EmptyDirVolumeSource, EnvVar, EnvVarSource, Pod, PodSpec,
    ResourceRequirements, SeccompProfile, SecretKeySelector, SecurityContext, Volume, VolumeMount,
};
use k8s_openapi::apimachinery::pkg::api::resource::Quantity;
use k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;

use crate::activities::token::{
    ENV_SANDBOX_NAMESPACE, LABEL_MANAGED_BY, LABEL_RUN_ID, MANAGED_BY, SECRET_KEY,
};
use crate::workflows::run::EXECUTE_SCHEDULE_TO_CLOSE;

/// Required: runner image, pinned by digest (`repo@sha256:<64 hex>`).
pub const ENV_IMAGE: &str = "AGENT_RUNTIME_SANDBOX_IMAGE";
/// Required: `runtimeClassName` of the sandbox pods.
pub const ENV_RUNTIME_CLASS: &str = "AGENT_RUNTIME_SANDBOX_RUNTIME_CLASS";
pub const ENV_CPU_REQUEST: &str = "AGENT_RUNTIME_SANDBOX_CPU_REQUEST";
pub const ENV_CPU_LIMIT: &str = "AGENT_RUNTIME_SANDBOX_CPU_LIMIT";
pub const ENV_MEMORY_REQUEST: &str = "AGENT_RUNTIME_SANDBOX_MEMORY_REQUEST";
pub const ENV_MEMORY_LIMIT: &str = "AGENT_RUNTIME_SANDBOX_MEMORY_LIMIT";
/// Required (T182): `ephemeral-storage` limit of the runner container (Kubernetes quantity). The
/// kubelet evicts the pod above it: the writable layer, the logs and the `/state` emptyDir count.
pub const ENV_EPHEMERAL_STORAGE_LIMIT: &str = "AGENT_RUNTIME_SANDBOX_EPHEMERAL_STORAGE_LIMIT";
/// Required (T182): `sizeLimit` of the `/state` emptyDir (Kubernetes quantity).
pub const ENV_STATE_SIZE_LIMIT: &str = "AGENT_RUNTIME_SANDBOX_STATE_SIZE_LIMIT";
/// Required (T181): `activeDeadlineSeconds` of the sandbox pod. Whole seconds, at least the
/// `executeInSandbox` schedule-to-close bound ([`EXECUTE_SCHEDULE_TO_CLOSE`]). If
/// `deleteSandboxPod` fails after its retries, the kubelet still ends the pod (and its microVM)
/// at this deadline.
pub const ENV_ACTIVE_DEADLINE_SECONDS: &str = "AGENT_RUNTIME_SANDBOX_ACTIVE_DEADLINE_SECONDS";
/// Required: broker base URL as the runner sees it (`ANTHROPIC_BASE_URL`). It can differ from the
/// worker's `AGENT_RUNTIME_BROKER_URL`.
pub const ENV_SANDBOX_BROKER_URL: &str = "AGENT_RUNTIME_SANDBOX_BROKER_URL";
pub const ENV_RUNNER_MODEL: &str = "AGENT_RUNTIME_RUNNER_MODEL";
pub const ENV_RUNNER_BACKEND: &str = "AGENT_RUNTIME_RUNNER_BACKEND";
/// Optional runner limits (contract section 4). Tuning values: if unset, the pod gets no
/// variable and the runner uses its default. Each is a whole number greater than 0.
pub const ENV_RUNNER_MAX_REQUESTS: &str = "AGENT_RUNTIME_RUNNER_MAX_REQUESTS";
pub const ENV_RUNNER_RETRY_WINDOW_SECONDS: &str = "AGENT_RUNTIME_RUNNER_RETRY_WINDOW_SECONDS";
pub const ENV_RUNNER_REQUEST_TIMEOUT_SECONDS: &str = "AGENT_RUNTIME_RUNNER_REQUEST_TIMEOUT_SECONDS";
pub const ENV_RUNNER_IDLE_TIMEOUT_SECONDS: &str = "AGENT_RUNTIME_RUNNER_IDLE_TIMEOUT_SECONDS";
pub const ENV_RUNNER_MAX_ANSWER_TOKENS: &str = "AGENT_RUNTIME_RUNNER_MAX_ANSWER_TOKENS";
/// Optional: `runAsUser`/`runAsGroup`. Default [`DEFAULT_RUN_AS_USER`].
pub const ENV_RUN_AS_USER: &str = "AGENT_RUNTIME_SANDBOX_RUN_AS_USER";
/// Optional, test clusters only: base URL the runner tries to reach directly. If set, the
/// sandbox pods start in runner probe mode (`RUNNER_MODE=probe`, `PROBE_EGRESS_URL=<value>`).
/// Unset in prod: the pods run `RUNNER_MODE=run` (the runner default, no variable).
pub const ENV_PROBE_EGRESS_URL: &str = "AGENT_RUNTIME_PROBE_EGRESS_URL";
/// The user of the runner image (`runner/Containerfile`, distroless `nonroot`). It is neither a
/// host nor a name, so it may default.
pub const DEFAULT_RUN_AS_USER: i64 = 65532;

/// Writable `emptyDir` of the runner (`RUNNER_STATE_DIR`). The root filesystem stays read-only.
const STATE_DIR: &str = "/state";
const STATE_VOLUME: &str = "state";
const CONTAINER_NAME: &str = "runner";
/// The runner handles SIGTERM at once; a short grace period frees the sandbox quickly.
const TERMINATION_GRACE_SECONDS: i64 = 10;

/// Runner backend (`RUNNER_BACKEND`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunnerBackend {
    MessagesApi,
    AgentSdk,
}

impl RunnerBackend {
    /// Value of `RUNNER_BACKEND`: `messages_api` or `agent_sdk`.
    pub fn as_env_value(self) -> &'static str {
        match self {
            Self::MessagesApi => "messages_api",
            Self::AgentSdk => "agent_sdk",
        }
    }
}

/// Runner limits (contract section 4). `None`: the pod gets no variable; the runner default applies.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RunnerLimits {
    /// `RUNNER_MAX_REQUESTS`: model requests in total, retries included.
    pub max_requests: Option<u32>,
    /// `RUNNER_RETRY_WINDOW_SECONDS`: time limit for retries on 429/529.
    pub retry_window_seconds: Option<u32>,
    /// `RUNNER_REQUEST_TIMEOUT_SECONDS`: time limit for the response headers of one request.
    pub request_timeout_seconds: Option<u32>,
    /// `RUNNER_IDLE_TIMEOUT_SECONDS`: time limit with no stream data.
    pub idle_timeout_seconds: Option<u32>,
    /// `RUNNER_MAX_ANSWER_TOKENS`: answer-token cap of both backends.
    pub max_answer_tokens: Option<u32>,
}

impl RunnerLimits {
    /// Pairs of runner variable name and value, for the set values only.
    fn env(&self) -> Vec<(&'static str, u32)> {
        [
            ("RUNNER_MAX_REQUESTS", self.max_requests),
            ("RUNNER_RETRY_WINDOW_SECONDS", self.retry_window_seconds),
            (
                "RUNNER_REQUEST_TIMEOUT_SECONDS",
                self.request_timeout_seconds,
            ),
            ("RUNNER_IDLE_TIMEOUT_SECONDS", self.idle_timeout_seconds),
            ("RUNNER_MAX_ANSWER_TOKENS", self.max_answer_tokens),
        ]
        .into_iter()
        .filter_map(|(name, value)| value.map(|v| (name, v)))
        .collect()
    }
}

/// Sandbox settings. All values come from configuration. Only the user and the runner limits
/// may default.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SandboxConfig {
    /// Namespace of the sandbox pods (e.g. `agents-sandbox`).
    pub namespace: String,
    /// Runner image, pinned by digest (`repo@sha256:<64 hex>`).
    pub image: String,
    /// `runtimeClassName` (e.g. `kata-qemu-runtime-rs`).
    pub runtime_class: String,
    pub cpu_request: String,
    pub cpu_limit: String,
    pub memory_request: String,
    pub memory_limit: String,
    /// `ephemeral-storage` limit of the container (T182).
    pub ephemeral_storage_limit: String,
    /// `sizeLimit` of the `/state` emptyDir (T182).
    pub state_size_limit: String,
    /// `activeDeadlineSeconds` of the pod (T181). At least the `executeInSandbox`
    /// schedule-to-close bound, so it never cuts a healthy run.
    pub active_deadline_seconds: i64,
    /// `ANTHROPIC_BASE_URL`: the credential broker.
    pub anthropic_base_url: String,
    /// `RUNNER_MODEL`.
    pub model: String,
    /// `RUNNER_BACKEND`.
    pub backend: RunnerBackend,
    /// `runAsUser` and `runAsGroup` (the runner image uses 65532).
    pub run_as_user: i64,
    /// Probe mode (credential probe test, quickstart scenario 11): `PROBE_EGRESS_URL` of the
    /// runner. `None` (always in prod): the runner runs normally.
    pub probe_egress_url: Option<String>,
    /// Runner limits; unset values leave the runner defaults.
    pub runner_limits: RunnerLimits,
}

/// One run. `token_secret_name` is the Secret from `issueRunToken` (key `token`).
/// `prompt` becomes the literal env var `RUN_PROMPT` (research R14); there is no prompt Secret.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PodRequest {
    pub run_id: String,
    pub token_secret_name: String,
    pub prompt: String,
}

/// Configuration error. Reasons are fixed text, never values.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SandboxConfigError(pub String);

impl fmt::Display for SandboxConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for SandboxConfigError {}

impl SandboxConfig {
    /// Reads the process environment. Names of all missing or invalid variables are listed
    /// together; values are never printed.
    pub fn from_env() -> Result<Self, SandboxConfigError> {
        Self::from_lookup(|name| std::env::var(name).ok())
    }

    /// Same as [`from_env`](Self::from_env) with an injected lookup (tests).
    pub fn from_lookup(
        lookup: impl Fn(&str) -> Option<String>,
    ) -> Result<Self, SandboxConfigError> {
        let get = |name: &str| {
            lookup(name)
                .map(|v| v.trim().to_owned())
                .filter(|v| !v.is_empty())
        };
        let mut missing: Vec<&str> = Vec::new();
        let mut invalid: Vec<String> = Vec::new();
        let mut required = |name: &'static str| {
            let v = get(name);
            if v.is_none() {
                missing.push(name);
            }
            v.unwrap_or_default()
        };
        let namespace = required(ENV_SANDBOX_NAMESPACE);
        let image = required(ENV_IMAGE);
        let runtime_class = required(ENV_RUNTIME_CLASS);
        let cpu_request = required(ENV_CPU_REQUEST);
        let cpu_limit = required(ENV_CPU_LIMIT);
        let memory_request = required(ENV_MEMORY_REQUEST);
        let memory_limit = required(ENV_MEMORY_LIMIT);
        let ephemeral_storage_limit = required(ENV_EPHEMERAL_STORAGE_LIMIT);
        let state_size_limit = required(ENV_STATE_SIZE_LIMIT);
        let deadline_text = required(ENV_ACTIVE_DEADLINE_SECONDS);
        let anthropic_base_url = required(ENV_SANDBOX_BROKER_URL);
        let model = required(ENV_RUNNER_MODEL);
        let backend_text = required(ENV_RUNNER_BACKEND);
        let backend = match backend_text.as_str() {
            "" => RunnerBackend::MessagesApi,
            "messages_api" => RunnerBackend::MessagesApi,
            "agent_sdk" => RunnerBackend::AgentSdk,
            _ => {
                invalid.push(format!(
                    "{ENV_RUNNER_BACKEND} must be messages_api or agent_sdk"
                ));
                RunnerBackend::MessagesApi
            }
        };
        let run_as_user = match get(ENV_RUN_AS_USER) {
            None => DEFAULT_RUN_AS_USER,
            Some(v) => v.parse::<i64>().unwrap_or_else(|_| {
                invalid.push(format!("{ENV_RUN_AS_USER} is not an integer"));
                DEFAULT_RUN_AS_USER
            }),
        };
        let active_deadline_seconds = if deadline_text.is_empty() {
            0
        } else {
            deadline_text.parse::<i64>().unwrap_or_else(|_| {
                invalid.push(format!(
                    "{ENV_ACTIVE_DEADLINE_SECONDS} must be a whole number of seconds"
                ));
                // Listed once: the bound check below does not report it again.
                EXECUTE_SCHEDULE_TO_CLOSE.as_secs() as i64
            })
        };
        let probe_egress_url = get(ENV_PROBE_EGRESS_URL);
        let mut limit = |name: &'static str| {
            get(name).and_then(|v| match v.parse::<u32>() {
                Ok(n) if n > 0 => Some(n),
                _ => {
                    invalid.push(format!("{name} must be a whole number greater than 0"));
                    None
                }
            })
        };
        let runner_limits = RunnerLimits {
            max_requests: limit(ENV_RUNNER_MAX_REQUESTS),
            retry_window_seconds: limit(ENV_RUNNER_RETRY_WINDOW_SECONDS),
            request_timeout_seconds: limit(ENV_RUNNER_REQUEST_TIMEOUT_SECONDS),
            idle_timeout_seconds: limit(ENV_RUNNER_IDLE_TIMEOUT_SECONDS),
            max_answer_tokens: limit(ENV_RUNNER_MAX_ANSWER_TOKENS),
        };
        let config = Self {
            runner_limits,
            probe_egress_url,
            namespace,
            image,
            runtime_class,
            cpu_request,
            cpu_limit,
            memory_request,
            memory_limit,
            ephemeral_storage_limit,
            state_size_limit,
            active_deadline_seconds,
            anthropic_base_url,
            model,
            backend,
            run_as_user,
        };
        let mut parts = Vec::new();
        if !missing.is_empty() {
            parts.push(format!(
                "missing required environment variables: {}",
                missing.join(", ")
            ));
        }
        parts.extend(invalid);
        // Value checks only for variables that are present: a missing one is already listed.
        if missing.is_empty()
            && let Err(e) = config.validate_with_names()
        {
            parts.push(e.0);
        }
        if parts.is_empty() {
            Ok(config)
        } else {
            Err(SandboxConfigError(parts.join("; ")))
        }
    }

    /// Rejects an image without a `@sha256:<64 hex>` digest, blank required fields, bad
    /// Kubernetes quantities, a non-http(s) broker URL, `run_as_user <= 0` and a pod deadline
    /// below the `executeInSandbox` schedule-to-close bound. Error text names fields, never
    /// values.
    pub fn validate(&self) -> Result<(), SandboxConfigError> {
        self.validate_with_names()
    }

    fn validate_with_names(&self) -> Result<(), SandboxConfigError> {
        let mut problems: Vec<String> = Vec::new();
        for (name, value) in [
            ("namespace", &self.namespace),
            ("image", &self.image),
            ("runtime_class", &self.runtime_class),
            ("cpu_request", &self.cpu_request),
            ("cpu_limit", &self.cpu_limit),
            ("memory_request", &self.memory_request),
            ("memory_limit", &self.memory_limit),
            ("ephemeral_storage_limit", &self.ephemeral_storage_limit),
            ("state_size_limit", &self.state_size_limit),
            ("anthropic_base_url", &self.anthropic_base_url),
            ("model", &self.model),
        ] {
            if value.trim().is_empty() {
                problems.push(format!("{name} is blank"));
            }
        }
        if !self.image.trim().is_empty() && !is_digest_pinned(&self.image) {
            problems.push("image must be pinned by digest (repo@sha256:<64 hex>)".to_owned());
        }
        for (name, value) in [
            ("cpu_request", &self.cpu_request),
            ("cpu_limit", &self.cpu_limit),
            ("memory_request", &self.memory_request),
            ("memory_limit", &self.memory_limit),
            ("ephemeral_storage_limit", &self.ephemeral_storage_limit),
            ("state_size_limit", &self.state_size_limit),
        ] {
            if !value.trim().is_empty() && !is_quantity(value) {
                problems.push(format!("{name} is not a Kubernetes quantity"));
            }
        }
        if !self.anthropic_base_url.trim().is_empty()
            && !(self.anthropic_base_url.starts_with("http://")
                || self.anthropic_base_url.starts_with("https://"))
        {
            problems.push("anthropic_base_url is not an http(s) URL".to_owned());
        }
        if let Some(url) = &self.probe_egress_url
            && !(url.starts_with("http://") || url.starts_with("https://"))
        {
            problems.push("probe_egress_url is not an http(s) URL".to_owned());
        }
        let bound = EXECUTE_SCHEDULE_TO_CLOSE.as_secs();
        if u64::try_from(self.active_deadline_seconds).map_or(true, |d| d < bound) {
            problems.push(format!(
                "active_deadline_seconds must be at least {bound} (the executeInSandbox schedule-to-close bound)"
            ));
        }
        if self.run_as_user <= 0 {
            problems.push("run_as_user must be greater than 0".to_owned());
        }
        if problems.is_empty() {
            Ok(())
        } else {
            Err(SandboxConfigError(problems.join("; ")))
        }
    }
}

/// `<name>@sha256:<64 lowercase hex>` with a non-empty name.
fn is_digest_pinned(image: &str) -> bool {
    match image.rsplit_once("@sha256:") {
        Some((name, hex)) => {
            !name.is_empty()
                && !name.contains(char::is_whitespace)
                && hex.len() == 64
                && hex
                    .bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        }
        None => false,
    }
}

/// Kubernetes quantity: unsigned decimal number, then nothing, a binary or decimal SI suffix,
/// or a decimal exponent (`e3`, `E-2`). Zero is rejected: a zero limit is not a valid sandbox size.
fn is_quantity(text: &str) -> bool {
    let b = text.as_bytes();
    let mut i = 0;
    let mut digits = 0;
    let mut nonzero = false;
    while i < b.len() && b[i].is_ascii_digit() {
        nonzero |= b[i] != b'0';
        digits += 1;
        i += 1;
    }
    if i < b.len() && b[i] == b'.' {
        i += 1;
        while i < b.len() && b[i].is_ascii_digit() {
            nonzero |= b[i] != b'0';
            digits += 1;
            i += 1;
        }
    }
    if digits == 0 || !nonzero {
        return false;
    }
    let suffix = &text[i..];
    if matches!(
        suffix,
        "" | "n"
            | "u"
            | "m"
            | "k"
            | "M"
            | "G"
            | "T"
            | "P"
            | "E"
            | "Ki"
            | "Mi"
            | "Gi"
            | "Ti"
            | "Pi"
            | "Ei"
    ) {
        return true;
    }
    match suffix.strip_prefix(['e', 'E']) {
        Some(exp) => {
            let exp = exp.strip_prefix(['+', '-']).unwrap_or(exp);
            !exp.is_empty() && exp.bytes().all(|c| c.is_ascii_digit())
        }
        None => false,
    }
}

/// Name of the sandbox pod for a run: `run-<runId>`.
pub fn pod_name(run_id: &str) -> String {
    format!("run-{run_id}")
}

/// Builds the sandbox pod. Pure: no I/O.
pub fn build_pod(config: &SandboxConfig, request: &PodRequest) -> Pod {
    let literal = |name: &str, value: &str| EnvVar {
        name: name.to_owned(),
        value: Some(value.to_owned()),
        value_from: None,
    };
    let mut env = vec![
        literal("RUN_ID", &request.run_id),
        literal("RUN_PROMPT", &request.prompt),
        literal("ANTHROPIC_BASE_URL", &config.anthropic_base_url),
        EnvVar {
            name: "ANTHROPIC_API_KEY".to_owned(),
            value: None,
            value_from: Some(EnvVarSource {
                secret_key_ref: Some(SecretKeySelector {
                    name: request.token_secret_name.clone(),
                    key: SECRET_KEY.to_owned(),
                    optional: Some(false),
                }),
                ..Default::default()
            }),
        },
        literal("RUNNER_MODEL", &config.model),
        literal("RUNNER_BACKEND", config.backend.as_env_value()),
        literal("RUNNER_STATE_DIR", STATE_DIR),
    ];
    for (name, value) in config.runner_limits.env() {
        env.push(literal(name, &value.to_string()));
    }
    if let Some(url) = &config.probe_egress_url {
        env.push(literal("RUNNER_MODE", "probe"));
        env.push(literal("PROBE_EGRESS_URL", url));
    }
    let quantities = |cpu: &str, memory: &str| {
        BTreeMap::from([
            ("cpu".to_owned(), Quantity(cpu.to_owned())),
            ("memory".to_owned(), Quantity(memory.to_owned())),
        ])
    };
    let container = Container {
        name: CONTAINER_NAME.to_owned(),
        image: Some(config.image.clone()),
        env: Some(env),
        resources: Some(ResourceRequirements {
            requests: Some(quantities(&config.cpu_request, &config.memory_request)),
            limits: Some({
                let mut limits = quantities(&config.cpu_limit, &config.memory_limit);
                limits.insert(
                    "ephemeral-storage".to_owned(),
                    Quantity(config.ephemeral_storage_limit.clone()),
                );
                limits
            }),
            ..Default::default()
        }),
        security_context: Some(SecurityContext {
            run_as_non_root: Some(true),
            run_as_user: Some(config.run_as_user),
            run_as_group: Some(config.run_as_user),
            read_only_root_filesystem: Some(true),
            allow_privilege_escalation: Some(false),
            privileged: Some(false),
            capabilities: Some(Capabilities {
                drop: Some(vec!["ALL".to_owned()]),
                add: None,
            }),
            seccomp_profile: Some(SeccompProfile {
                type_: "RuntimeDefault".to_owned(),
                localhost_profile: None,
            }),
            ..Default::default()
        }),
        volume_mounts: Some(vec![VolumeMount {
            name: STATE_VOLUME.to_owned(),
            mount_path: STATE_DIR.to_owned(),
            read_only: Some(false),
            ..Default::default()
        }]),
        ..Default::default()
    };
    Pod {
        metadata: ObjectMeta {
            name: Some(pod_name(&request.run_id)),
            namespace: Some(config.namespace.clone()),
            labels: Some(BTreeMap::from([
                ("sandbox".to_owned(), "true".to_owned()),
                (LABEL_RUN_ID.to_owned(), request.run_id.clone()),
                (LABEL_MANAGED_BY.to_owned(), MANAGED_BY.to_owned()),
            ])),
            ..Default::default()
        },
        spec: Some(PodSpec {
            containers: vec![container],
            runtime_class_name: Some(config.runtime_class.clone()),
            restart_policy: Some("Never".to_owned()),
            automount_service_account_token: Some(false),
            enable_service_links: Some(false),
            termination_grace_period_seconds: Some(TERMINATION_GRACE_SECONDS),
            // T181: ends the pod if `deleteSandboxPod` fails after its retries (SC-008).
            active_deadline_seconds: Some(config.active_deadline_seconds),
            volumes: Some(vec![Volume {
                name: STATE_VOLUME.to_owned(),
                // Disk, not tmpfs (no `medium: Memory`): it counts against `ephemeral-storage`.
                empty_dir: Some(EmptyDirVolumeSource {
                    size_limit: Some(Quantity(config.state_size_limit.clone())),
                    ..Default::default()
                }),
                ..Default::default()
            }]),
            ..Default::default()
        }),
        status: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DIGEST: &str = "sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    fn full_env() -> BTreeMap<&'static str, String> {
        BTreeMap::from([
            (ENV_SANDBOX_NAMESPACE, "agents-sandbox".to_owned()),
            (ENV_IMAGE, format!("registry.example.test/r@{DIGEST}")),
            (ENV_RUNTIME_CLASS, "rc-secret-value".to_owned()),
            (ENV_CPU_REQUEST, "100m".to_owned()),
            (ENV_CPU_LIMIT, "1".to_owned()),
            (ENV_MEMORY_REQUEST, "128Mi".to_owned()),
            (ENV_MEMORY_LIMIT, "512Mi".to_owned()),
            (ENV_EPHEMERAL_STORAGE_LIMIT, "1Gi".to_owned()),
            (ENV_STATE_SIZE_LIMIT, "256Mi".to_owned()),
            (ENV_ACTIVE_DEADLINE_SECONDS, "3900".to_owned()),
            (ENV_SANDBOX_BROKER_URL, "http://broker.test:8080".to_owned()),
            (ENV_RUNNER_MODEL, "m".to_owned()),
            (ENV_RUNNER_BACKEND, "agent_sdk".to_owned()),
        ])
    }

    fn load(env: &BTreeMap<&'static str, String>) -> Result<SandboxConfig, SandboxConfigError> {
        SandboxConfig::from_lookup(|n| env.get(n).cloned())
    }

    #[test]
    fn from_env_reads_all_values_and_defaults_the_user() {
        let cfg = load(&full_env()).expect("valid");
        assert_eq!(cfg.run_as_user, 65532);
        assert_eq!(cfg.backend, RunnerBackend::AgentSdk);
        assert_eq!(cfg.runtime_class, "rc-secret-value");
    }

    #[test]
    fn from_env_lists_every_missing_name_and_no_value() {
        let mut env = full_env();
        env.remove(ENV_IMAGE);
        env.remove(ENV_RUNNER_MODEL);
        env.insert(ENV_CPU_LIMIT, "  ".to_owned());
        let msg = load(&env).unwrap_err().to_string();
        for name in [ENV_IMAGE, ENV_RUNNER_MODEL, ENV_CPU_LIMIT] {
            assert!(msg.contains(name), "{name} listed");
        }
        assert!(!msg.contains("rc-secret-value"));
        assert!(!msg.contains("broker.test"));
    }

    #[test]
    fn from_env_rejects_tag_only_image_without_printing_it() {
        let mut env = full_env();
        env.insert(
            ENV_IMAGE,
            "registry.example.test/secret-name:latest".to_owned(),
        );
        let msg = load(&env).unwrap_err().to_string();
        assert!(msg.contains("image"));
        assert!(!msg.contains("secret-name"));
    }

    #[test]
    fn from_env_rejects_bad_quantity_backend_and_user() {
        let mut env = full_env();
        env.insert(ENV_MEMORY_LIMIT, "lots".to_owned());
        env.insert(ENV_RUNNER_BACKEND, "other".to_owned());
        env.insert(ENV_RUN_AS_USER, "0".to_owned());
        let msg = load(&env).unwrap_err().to_string();
        assert!(msg.contains("memory_limit"));
        assert!(msg.contains(ENV_RUNNER_BACKEND));
        assert!(msg.contains("run_as_user"));
        env.insert(ENV_RUN_AS_USER, "abc".to_owned());
        assert!(
            load(&env)
                .unwrap_err()
                .to_string()
                .contains(ENV_RUN_AS_USER)
        );
    }

    #[test]
    fn runner_limits_are_optional_and_named_when_invalid() {
        let cfg = load(&full_env()).expect("valid");
        assert_eq!(cfg.runner_limits, RunnerLimits::default());
        let mut env = full_env();
        env.insert(ENV_RUNNER_MAX_ANSWER_TOKENS, "8192".to_owned());
        env.insert(ENV_RUNNER_IDLE_TIMEOUT_SECONDS, "abc".to_owned());
        let msg = load(&env).unwrap_err().to_string();
        assert!(msg.contains(ENV_RUNNER_IDLE_TIMEOUT_SECONDS), "{msg}");
        assert!(!msg.contains(ENV_RUNNER_MAX_ANSWER_TOKENS), "{msg}");
        assert!(!msg.contains("abc"), "{msg}");
    }

    #[test]
    fn quantities() {
        for ok in [
            "1", "100m", "0.5", "128Mi", "1Gi", "2G", "1e3", "1E-3", "500u",
        ] {
            assert!(is_quantity(ok), "{ok}");
        }
        for bad in ["", "m", "0", "0m", "-1", "1 Gi", "1GB", "1e", "abc", "1Mi2"] {
            assert!(!is_quantity(bad), "{bad}");
        }
    }

    #[test]
    fn validate_rejects_blank_user_and_digest_variants() {
        let mut cfg = load(&full_env()).unwrap();
        cfg.run_as_user = 0;
        assert!(cfg.validate().is_err());
        cfg.run_as_user = 1;
        cfg.model = " ".into();
        assert!(cfg.validate().is_err());
        assert!(!is_digest_pinned(
            "r@sha256:ABCDEF0123456789abcdef0123456789abcdef0123456789abcdef0123456789"
        ));
        assert!(!is_digest_pinned(&format!("@{DIGEST}")));
        assert!(is_digest_pinned(&format!("r:1@{DIGEST}")));
    }
}
