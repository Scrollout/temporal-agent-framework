//! Pure sandbox pod-spec builder. No cluster access: input is configuration plus a run request,
//! output is a typed `Pod`.
//!
//! STUB (T041): the interface is fixed by `tests/integration/sandbox_pod.rs`. T042 replaces the
//! `unimplemented!("T042")` bodies. Do not change a signature without changing the tests.
use std::fmt;

use k8s_openapi::api::core::v1::Pod;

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

/// Sandbox settings. All values come from configuration; there are no defaults here.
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
    /// `ANTHROPIC_BASE_URL`: the credential broker.
    pub anthropic_base_url: String,
    /// `RUNNER_MODEL`.
    pub model: String,
    /// `RUNNER_BACKEND`.
    pub backend: RunnerBackend,
    /// `runAsUser` and `runAsGroup` (the runner image uses 65532).
    pub run_as_user: i64,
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
    /// Rejects an image without a `@sha256:<64 hex>` digest and blank required fields.
    pub fn validate(&self) -> Result<(), SandboxConfigError> {
        unimplemented!("T042")
    }
}

/// Name of the sandbox pod for a run: `run-<runId>`.
pub fn pod_name(_run_id: &str) -> String {
    unimplemented!("T042")
}

/// Builds the sandbox pod. Pure: no I/O.
pub fn build_pod(_config: &SandboxConfig, _request: &PodRequest) -> Pod {
    unimplemented!("T042")
}
