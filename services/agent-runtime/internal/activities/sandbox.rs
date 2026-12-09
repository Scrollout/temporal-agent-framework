//! `executeInSandbox` (contract: contracts/internal-contracts.md sections 1, 2 and 4).
//!
//! Test-first stub (T046). The behaviour comes with T054. The interface is fixed by
//! `tests/integration/execute_in_sandbox.rs`.
//!
//! - Create the pod `run-<runId>` from [`build_pod`](crate::sandbox::pod::build_pod). If it
//!   exists (`409`), reattach to it: a retry never creates a second pod and never a prompt
//!   Secret.
//! - Wait until the pod runs (poll `GET pods/{name}`). If it does not start, fail with a readable
//!   reason.
//! - Follow `GET pods/{name}/log?follow=true` of container `runner`. Parse the runner JSON lines
//!   (contract section 4) and forward the chunks with `seq` greater than `after_seq` in batches to
//!   `POST /internal/v1/runs/{id}/chunks` of control-api (`Authorization: Bearer`, `X-Owner-Id`).
//! - Call `heartbeat(last_forwarded_seq)` after each forwarded batch and while the runner is
//!   silent (e.g. it waits on a provider rate limit).
//! - `done` → `Ok(())`. `error` → non-retryable failure with the runner's reason. The final state
//!   is not reported here: the workflow calls `reportState`.
use std::fmt;
use std::time::Duration;

use kube::Client;

use super::ExecuteInSandboxInput;
use crate::sandbox::pod::SandboxConfig;

/// Settings of `executeInSandbox` beyond the pod spec. No defaults for hosts.
/// No `Debug`: holds the ingest credential.
#[derive(Clone)]
pub struct ExecuteConfig {
    /// Base URL of the control-api ingest API, e.g. `http://control-api:8080`.
    pub ingest_url: String,
    /// Service credential of the ingest API (`Authorization: Bearer <value>`).
    pub ingest_token: String,
    /// The pod must reach `Running` within this time, else the sandbox "cannot start".
    pub pod_start_timeout: Duration,
    /// Interval between two `GET pods/{name}` while waiting for the pod.
    pub pod_poll_interval: Duration,
    /// A batch is sent when it holds this many chunks ...
    pub batch_max_chunks: usize,
    /// ... or when its oldest chunk waited this long.
    pub batch_max_delay: Duration,
    /// Longest time between two heartbeats, also while the runner prints nothing.
    pub heartbeat_interval: Duration,
}

/// Failure of `executeInSandbox`: readable, never holds a token, a credential, or the prompt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SandboxError {
    pub retryable: bool,
    pub message: String,
}

impl fmt::Display for SandboxError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for SandboxError {}

impl SandboxError {
    /// Temporal failure: retryable or non-retryable, with the readable message.
    pub fn into_activity_error(self) -> temporalio_sdk::activities::ActivityError {
        let failure = if self.retryable {
            temporalio_sdk::ApplicationFailure::new(self.message)
        } else {
            temporalio_sdk::ApplicationFailure::non_retryable(self.message)
        };
        temporalio_sdk::activities::ActivityError::application(failure)
    }
}

/// State of `executeInSandbox`: the pod API of the sandbox namespace and the ingest client.
pub struct SandboxService {
    sandbox: SandboxConfig,
    execute: ExecuteConfig,
    kube: Client,
}

impl SandboxService {
    pub fn new(
        sandbox: SandboxConfig,
        execute: ExecuteConfig,
        kube: Client,
    ) -> Result<Self, reqwest::Error> {
        Ok(Self {
            sandbox,
            execute,
            kube,
        })
    }

    /// Runs the sandbox for one run until the runner prints `done` or `error`.
    /// `after_seq` is the last forwarded `seq` from the heartbeat details of an earlier attempt
    /// (0 on the first attempt).
    pub async fn execute(
        &self,
        input: &ExecuteInSandboxInput,
        after_seq: u32,
        heartbeat: &(dyn Fn(u32) + Send + Sync),
    ) -> Result<(), SandboxError> {
        let _ = (
            &self.sandbox,
            &self.execute,
            &self.kube,
            input,
            after_seq,
            heartbeat,
        );
        todo!("T054: executeInSandbox")
    }
}
