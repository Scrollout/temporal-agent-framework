//! Run token activities (T039): `issueRunToken` and `revokeRunToken`.
//!
//! Contract: `specs/001-tracer-bullet/contracts/internal-contracts.md` sections 1 and 3.
//!
//! - `issue` asks the broker for a run token (`POST /internal/v1/run-tokens`), writes it into the
//!   per-run Secret `<prefix>run-<runId>-token` (key `token`, type `Opaque`) in the sandbox
//!   namespace, and returns the Secret name. The token never enters workflow history, logs, or
//!   error messages.
//! - `revoke` deletes the token at the broker (`DELETE /internal/v1/run-tokens/{runId}`) and
//!   deletes the Secret. Both steps are idempotent: broker 204 or 404 and Secret NotFound count
//!   as success. If both steps fail, the Secret failure is not hidden: the broker error wins
//!   (a live token is the worse state).
//!
//! Idempotency of `issue`: the broker revokes the active token of the run when it mints a new one
//! (broker `tokens` module, "Re-issue"), and this module deletes then re-creates an existing
//! Secret. A retry after a lost response therefore leaves one valid token, held by one Secret.
//! The Secret operations need only the verbs `create`, `delete` (and `get`) in the sandbox
//! namespace: no `patch` or `update`.

use std::collections::BTreeMap;
use std::fmt;
use std::time::Duration;

use k8s_openapi::api::core::v1::Secret;
use k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use kube::api::{DeleteParams, PostParams};
use kube::{Api, Client};
use tracing::Instrument;

use super::metrics::ActivityMetrics;
use super::{IssuedToken, broker_client};
use telemetry::RedactingMeter;

/// Required: base URL of the credential-broker token API, e.g. `http://credential-broker:8080`.
pub const ENV_BROKER_URL: &str = "AGENT_RUNTIME_BROKER_URL";
/// Required: namespace of the sandbox pods and the per-run Secrets.
pub const ENV_SANDBOX_NAMESPACE: &str = "AGENT_RUNTIME_SANDBOX_NAMESPACE";
/// Optional: prefix of the Secret name. Empty or unset: no prefix.
pub const ENV_SECRET_PREFIX: &str = "AGENT_RUNTIME_SECRET_PREFIX";

/// Key of the run token inside the Secret. The sandbox pod maps it to `ANTHROPIC_API_KEY`.
pub const SECRET_KEY: &str = "token";
/// Label values written on every per-run Secret.
pub const LABEL_MANAGED_BY: &str = "app.kubernetes.io/managed-by";
pub const MANAGED_BY: &str = "agent-runtime";
pub const LABEL_RUN_ID: &str = "run-id";

/// Timeout of one broker call. Below the 30 s activity timeout, so the activity can retry.
const BROKER_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_RUN_ID_LEN: usize = 200;

/// Configuration error: variable names and fixed reasons only, never values.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct ConfigError {
    pub missing: Vec<String>,
    pub invalid: Vec<String>,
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

/// Settings of the token activities. No defaults for hosts or namespaces.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TokenConfig {
    pub broker_url: String,
    pub sandbox_namespace: String,
    pub secret_prefix: String,
}

impl TokenConfig {
    /// Reads the process environment. Fails if a required variable is missing or blank.
    pub fn from_env() -> Result<Self, ConfigError> {
        Self::from_lookup(|name| std::env::var(name).ok())
    }

    /// Same as [`from_env`](Self::from_env) with an injected lookup (tests).
    pub fn from_lookup(lookup: impl Fn(&str) -> Option<String>) -> Result<Self, ConfigError> {
        let get = |name: &str| {
            lookup(name)
                .map(|v| v.trim().to_owned())
                .filter(|v| !v.is_empty())
        };
        let mut error = ConfigError::default();
        let broker_url = get(ENV_BROKER_URL);
        let namespace = get(ENV_SANDBOX_NAMESPACE);
        for (name, value) in [
            (ENV_BROKER_URL, &broker_url),
            (ENV_SANDBOX_NAMESPACE, &namespace),
        ] {
            if value.is_none() {
                error.missing.push(name.to_owned());
            }
        }
        let prefix = get(ENV_SECRET_PREFIX).unwrap_or_default();
        if let Some(url) = &broker_url
            && !reqwest::Url::parse(url).is_ok_and(|u| matches!(u.scheme(), "http" | "https"))
        {
            error
                .invalid
                .push(format!("{ENV_BROKER_URL} is not an http(s) URL"));
        }
        if !prefix.is_empty() && !is_dns_name(&prefix) {
            error.invalid.push(format!(
                "{ENV_SECRET_PREFIX} must hold lowercase letters, digits, '-' or '.'"
            ));
        }
        match (broker_url, namespace) {
            (Some(broker_url), Some(sandbox_namespace))
                if error.missing.is_empty() && error.invalid.is_empty() =>
            {
                Ok(Self {
                    broker_url,
                    sandbox_namespace,
                    secret_prefix: prefix,
                })
            }
            _ => Err(error),
        }
    }
}

fn is_dns_name(s: &str) -> bool {
    s.bytes()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'.')
}

/// Failure of a token activity: readable, never holds a token or a response body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TokenError {
    pub retryable: bool,
    pub message: String,
}

impl TokenError {
    fn retryable(message: impl Into<String>) -> Self {
        Self {
            retryable: true,
            message: message.into(),
        }
    }

    fn fatal(message: impl Into<String>) -> Self {
        Self {
            retryable: false,
            message: message.into(),
        }
    }
}

impl fmt::Display for TokenError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for TokenError {}

impl TokenError {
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

/// A run token. `Debug` never shows the value.
pub struct RunToken(String);

impl RunToken {
    fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for RunToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("RunToken([REDACTED])")
    }
}

/// Typed client of the broker token API. The HTTP calls come from the client that progenitor
/// generates from the broker OpenAPI contract (`build.rs`, `broker_client`). This wrapper owns
/// the timeout and maps every outcome to a `TokenError`.
///
/// Leak rule: the generated `Error` and response values are never formatted (`{}` or `{:?}`).
/// `InvalidResponsePayload` prints the response bytes, and on `201` those bytes are the token.
/// Errors are classified by variant and status code only.
#[derive(Clone)]
pub struct BrokerClient {
    api: broker_client::Client,
    base_url: String,
}

impl fmt::Debug for BrokerClient {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BrokerClient")
            .field("base_url", &self.base_url)
            .finish()
    }
}

/// Broker statuses that a retry can cure; every other 4xx is final.
fn status_is_transient(status: reqwest::StatusCode) -> bool {
    status.is_server_error() || matches!(status.as_u16(), 408 | 409 | 425 | 429)
}

/// Fixed-text error for a refused call. Only the status code is used.
fn refused(what: &str, status: reqwest::StatusCode) -> TokenError {
    let message = format!(
        "credential broker refused the token {what} (HTTP {})",
        status.as_u16()
    );
    if status_is_transient(status) {
        TokenError::retryable(message)
    } else {
        TokenError::fatal(message)
    }
}

/// Classifies a generated client error without formatting it (see the leak rule above).
fn classify(e: &broker_client::Error<broker_client::ByteStream>, what: &str) -> TokenError {
    use broker_client::Error;
    match e {
        // Unexpected status (also an error status that the contract does not list): the body is
        // not read.
        Error::UnexpectedResponse(r) => refused(what, r.status()),
        // Status the contract lists (400, 409, 500): the body is a stream that is not read.
        Error::ErrorResponse(r) => refused(what, r.status()),
        Error::CommunicationError(e) | Error::ResponseBodyError(e) => {
            // No `Display` of `e`: it can carry the URL. A fixed text is enough for the run result.
            if e.is_timeout() {
                TokenError::retryable("credential broker did not answer in time")
            } else {
                TokenError::retryable("credential broker is not reachable")
            }
        }
        Error::InvalidResponsePayload(..) => {
            TokenError::retryable("credential broker sent an invalid token response")
        }
        Error::InvalidRequest(_) | Error::InvalidUpgrade(_) | Error::Custom(_) => {
            TokenError::fatal("credential broker request could not be built")
        }
    }
}

impl BrokerClient {
    pub fn new(base_url: &str) -> Result<Self, reqwest::Error> {
        let http = reqwest::Client::builder()
            .timeout(BROKER_TIMEOUT)
            .redirect(reqwest::redirect::Policy::none())
            .build()?;
        let base_url = base_url.trim_end_matches('/').to_owned();
        Ok(Self {
            api: broker_client::Client::new_with_client(&base_url, http),
            base_url,
        })
    }

    /// `POST /internal/v1/run-tokens`. `run_id` MUST be validated by the caller.
    async fn issue(&self, run_id: &str) -> Result<RunToken, TokenError> {
        let issued = self
            .api
            .run_tokens_issue()
            .body_map(|b| b.run_id(run_id))
            .send()
            .await
            .map_err(|e| classify(&e, "request"))?;
        // The generated type derives `Debug`: take the string out at once, never print the value.
        Ok(RunToken(String::from(issued.into_inner().token)))
    }

    /// `DELETE /internal/v1/run-tokens/{runId}`: 204 and 404 are success.
    async fn revoke(&self, run_id: &str) -> Result<(), TokenError> {
        match self.api.run_tokens_revoke().run_id(run_id).send().await {
            Ok(_) => Ok(()),
            // 404 and any other 2xx status that the contract does not list.
            Err(broker_client::Error::UnexpectedResponse(r))
                if r.status().is_success() || r.status() == reqwest::StatusCode::NOT_FOUND =>
            {
                Ok(())
            }
            Err(e) => Err(classify(&e, "revoke")),
        }
    }
}

/// Maps a kube error to a token error. Only the HTTP code and the K8s reason are used, never the
/// message text.
fn kube_error(e: &kube::Error, verb: &str) -> TokenError {
    match e {
        kube::Error::Api(status) => {
            let code = status.code;
            match code {
                401 | 403 => TokenError::fatal(format!(
                    "kubernetes denied access: the agent-runtime ServiceAccount needs RBAC verb \
                     '{verb}' on secrets in the sandbox namespace (HTTP {code})"
                )),
                409 | 429 | 500..=599 => TokenError::retryable(format!(
                    "kubernetes secret {verb} failed, retry (HTTP {code})"
                )),
                _ => TokenError::fatal(format!(
                    "kubernetes rejected the secret {verb} (HTTP {code}, {})",
                    status.reason
                )),
            }
        }
        _ => TokenError::retryable(format!(
            "kubernetes secret {verb} failed, retry (transport)"
        )),
    }
}

fn is_not_found(e: &kube::Error) -> bool {
    matches!(e, kube::Error::Api(s) if s.code == 404)
}

fn is_conflict(e: &kube::Error) -> bool {
    matches!(e, kube::Error::Api(s) if s.code == 409)
}

/// Token activities state: broker client and the Secret API of the sandbox namespace.
pub struct TokenService {
    broker: BrokerClient,
    secrets: Api<Secret>,
    namespace: String,
    prefix: String,
    metrics: ActivityMetrics,
}

impl TokenService {
    pub fn new(config: &TokenConfig, kube: Client) -> Result<Self, reqwest::Error> {
        Self::with_metrics(config, kube, ActivityMetrics::global())
    }

    /// Like [`new`](Self::new), with the meter that receives the activity metrics (tests).
    pub fn with_meter(
        config: &TokenConfig,
        kube: Client,
        meter: &RedactingMeter,
    ) -> Result<Self, reqwest::Error> {
        Self::with_metrics(config, kube, ActivityMetrics::new(meter))
    }

    fn with_metrics(
        config: &TokenConfig,
        kube: Client,
        metrics: ActivityMetrics,
    ) -> Result<Self, reqwest::Error> {
        Ok(Self {
            broker: BrokerClient::new(&config.broker_url)?,
            secrets: Api::namespaced(kube, &config.sandbox_namespace),
            namespace: config.sandbox_namespace.clone(),
            prefix: config.secret_prefix.clone(),
            metrics,
        })
    }

    /// Name of the per-run Secret.
    pub fn secret_name(&self, run_id: &str) -> String {
        format!("{}run-{run_id}-token", self.prefix)
    }

    fn check_run_id(&self, run_id: &str) -> Result<(), TokenError> {
        let ok = !run_id.is_empty()
            && run_id.len() <= MAX_RUN_ID_LEN
            && run_id
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
            && !run_id.starts_with('-')
            && !run_id.ends_with('-');
        if ok {
            Ok(())
        } else {
            Err(TokenError::fatal(
                "run id is not valid for a Secret name (lowercase letters, digits and '-' only)",
            ))
        }
    }

    fn secret(&self, run_id: &str, name: &str, token: &RunToken) -> Secret {
        Secret {
            metadata: ObjectMeta {
                name: Some(name.to_owned()),
                namespace: Some(self.namespace.clone()),
                labels: Some(BTreeMap::from([
                    (LABEL_MANAGED_BY.to_owned(), MANAGED_BY.to_owned()),
                    (LABEL_RUN_ID.to_owned(), run_id.to_owned()),
                ])),
                ..ObjectMeta::default()
            },
            type_: Some("Opaque".to_owned()),
            string_data: Some(BTreeMap::from([(
                SECRET_KEY.to_owned(),
                token.expose().to_owned(),
            )])),
            ..Secret::default()
        }
    }

    /// `issueRunToken`: mint a token, store it in the per-run Secret, return the Secret name.
    pub async fn issue(&self, run_id: &str) -> Result<IssuedToken, TokenError> {
        self.metrics
            .observe(
                super::ISSUE_RUN_TOKEN,
                self.issue_inner(run_id)
                    .instrument(telemetry::run_span(run_id)),
            )
            .await
    }

    async fn issue_inner(&self, run_id: &str) -> Result<IssuedToken, TokenError> {
        self.check_run_id(run_id)?;
        let name = self.secret_name(run_id);
        let token = self.broker.issue(run_id).await?;
        let secret = self.secret(run_id, &name, &token);
        let params = PostParams::default();
        match self.secrets.create(&params, &secret).await {
            Ok(_) => {}
            Err(e) if is_conflict(&e) => {
                // A retry after a lost response: replace the old Secret with the new token.
                match self.secrets.delete(&name, &DeleteParams::default()).await {
                    Ok(_) => {}
                    Err(e) if is_not_found(&e) => {}
                    Err(e) => return Err(kube_error(&e, "delete")),
                }
                self.secrets
                    .create(&params, &secret)
                    .await
                    .map_err(|e| kube_error(&e, "create"))?;
            }
            Err(e) => return Err(kube_error(&e, "create")),
        }
        tracing::info!(run_id, secret = %name, "run token issued");
        Ok(IssuedToken { secret_name: name })
    }

    /// `revokeRunToken`: revoke at the broker, then delete the Secret. Both are idempotent.
    pub async fn revoke(&self, run_id: &str) -> Result<(), TokenError> {
        self.metrics
            .observe(
                super::REVOKE_RUN_TOKEN,
                self.revoke_inner(run_id)
                    .instrument(telemetry::run_span(run_id)),
            )
            .await
    }

    async fn revoke_inner(&self, run_id: &str) -> Result<(), TokenError> {
        self.check_run_id(run_id)?;
        let name = self.secret_name(run_id);
        // Always try both steps; the broker result decides first.
        let broker = self.broker.revoke(run_id).await;
        let secret = match self.secrets.delete(&name, &DeleteParams::default()).await {
            Ok(_) => Ok(()),
            Err(e) if is_not_found(&e) => Ok(()),
            Err(e) => Err(kube_error(&e, "delete")),
        };
        broker?;
        secret?;
        tracing::info!(run_id, secret = %name, "run token revoked");
        Ok(())
    }
}
