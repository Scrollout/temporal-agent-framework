//! Model proxy (T031). Contract: `api/v1/README.md`, "Model proxy".
//!
//! Flow per request (any method, any path):
//! 1. Read the run token from `x-api-key`. Hash it (SHA-256 of the full token) and call
//!    `consume_run_token`. Check and count are one atomic step in the database.
//! 2. Rejected → `403` `permission_error` with a fixed body, an audit record, and no upstream
//!    call. Not `401`: the runner maps an upstream `401` to "renew the credential", and a
//!    run-token rejection (limit reached, token expired or revoked) is no credential fault (T202).
//! 3. Accepted → rebuild the request: upstream URL, headers without hop-by-hop headers, `host`,
//!    `x-api-key` and `authorization`, then add the real credential (ADR-0002, R4). The request
//!    body is streamed.
//! 4. Before the credential leaves the broker, write the audit record with outcome `pending`
//!    (T176, constitution I: each use audited). If that insert fails: `503` with a fixed body and
//!    no upstream call.
//! 5. Stream the upstream response back unchanged (no buffering). Set the final outcome of the
//!    record once the upstream status is known: `forwarded`, or `upstream_error` for status >= 500.
//!
//! Credential hygiene: the credential lives in `BrokerConfig` and in the outgoing header only. The
//! header value is marked sensitive. Headers are never logged. Error bodies are fixed text.
//! Telemetry carries the run id and the outcome only.
//!
//! Decisions:
//! - Redirects are not followed: a redirect must not carry the credential to another host.
//! - Every failure body is fixed text. No token, credential, header value or error text is echoed.
//! - A failure after the token check uses `upstream_error` with no status when the upstream or the
//!   broker side fails, and `client_error` with no status when the client request body breaks.
//! - The record is written before the upstream call and completed when the upstream status is
//!   known, before the body ends. A break in the body after that stays `forwarded` (or
//!   `upstream_error` for status >= 500): one record per request, no second record. The break is
//!   logged at warn (run id only).
//! - A record that stays `pending` is a use with an unknown result (broker stopped, or the
//!   completion failed). The use is still on record.
//!
//! Error paths:
//!
//! | Path                                           | Response                       | Audit record                   | Log (run id, outcome only) |
//! |------------------------------------------------|--------------------------------|--------------------------------|----------------------------|
//! | Token missing, unknown, expired, revoked       | 403 fixed body                 | `rejected_token`, NULL status  | info                       |
//! | Token over its limit                           | 403 fixed body                 | `rejected_limit`, NULL status  | info                       |
//! | Token check fails (database error)             | 503 fixed body, no upstream    | none (database unreachable)    | error                      |
//! | Request target invalid                         | 400 fixed body, no upstream    | none                           | warn                       |
//! | Credential not a valid header value            | 502 fixed body, no upstream    | `upstream_error`, NULL status  | error                      |
//! | Audit insert fails before the upstream call    | 503 fixed body, no upstream    | none (no credential use)       | error                      |
//! | Client request body read fails                 | 400 fixed body                 | `client_error`, NULL status    | warn                       |
//! | Upstream connect error or connect timeout      | 502 fixed body                 | `upstream_error`, NULL status  | warn                       |
//! | Upstream silent before headers (timeout)       | 502 fixed body                 | `upstream_error`, NULL status  | warn                       |
//! | Upstream status >= 500                         | passed through                 | `upstream_error`, status       | info                       |
//! | Upstream status < 500                          | passed through                 | `forwarded`, status            | info                       |
//! | Upstream body breaks or times out              | headers sent; connection abort | unchanged (set at headers)     | warn                       |
//! | Audit completion fails after the upstream call | passed through or fixed body   | stays `pending`, NULL status   | error                      |

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use axum::body::Body;
use axum::extract::{Request, State};
use axum::http::header::{self, HeaderMap, HeaderName, HeaderValue};
use axum::http::{Method, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use futures_util::StreamExt;
use reqwest::Url;
use sqlx::PgPool;
use telemetry::{Counter, Histogram, RedactingMeter};
use tracing::Instrument;

use crate::tokens::hash_token;
use crate::tokens::validate::header_token;
use crate::{BrokerConfig, CredentialKind};

/// `run_id` of audit records for requests without a known token (`rejected_token`).
const UNKNOWN_RUN_ID: &str = "unknown";
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// Idle time between two reads of the upstream body. Streams are not cut by a total timeout.
const READ_TIMEOUT: Duration = Duration::from_secs(300);
/// The longest time a request keeps its audit record `pending` once its body is sent, if the
/// broker and the database work: the connect timeout plus the read timeout of the upstream
/// headers. The record is completed at the headers. The audit sweeper (`crate::sweep`) ends only
/// older records; a client that sends its body slower can get `unknown_result`.
pub(crate) const LONGEST_PENDING_USE: Duration =
    Duration::from_secs(CONNECT_TIMEOUT.as_secs() + READ_TIMEOUT.as_secs());

/// Run-token rejection (contract §3, T202). The runner matches this message: change it only with
/// the runner (`services/agent-runtime/runner/src/model.ts`).
const REJECTED_BODY: &str = r#"{"type":"error","error":{"type":"permission_error","message":"Run token rejected: the run reached its request limit, or its token expired or was revoked"}}"#;
const BAD_GATEWAY_BODY: &str =
    r#"{"type":"error","error":{"type":"api_error","message":"Upstream unavailable"}}"#;
const BAD_REQUEST_BODY: &str = r#"{"type":"error","error":{"type":"invalid_request_error","message":"Invalid request target"}}"#;
const UNAVAILABLE_BODY: &str =
    r#"{"type":"error","error":{"type":"api_error","message":"Token check unavailable"}}"#;
const AUDIT_UNAVAILABLE_BODY: &str =
    r#"{"type":"error","error":{"type":"api_error","message":"Audit unavailable"}}"#;

/// Headers that apply to one connection only (RFC 9110 7.6.1) and are not forwarded.
const HOP_BY_HOP: [&str; 9] = [
    "connection",
    "keep-alive",
    "proxy-authenticate",
    "proxy-authorization",
    "proxy-connection",
    "te",
    "trailer",
    "transfer-encoding",
    "upgrade",
];

/// Metric names (T099). One data point per audit outcome; the attribute set is bounded
/// (`outcome` is one of five fixed values). No run id, token or path in attributes.
pub(crate) const METRIC_REQUESTS: &str = "credential_broker.requests";
pub(crate) const METRIC_UPSTREAM_DURATION: &str = "credential_broker.upstream.duration";

/// Instruments of the proxy. Cheap to clone.
#[derive(Clone)]
pub(crate) struct ProxyMetrics {
    requests: Counter,
    upstream_duration: Histogram,
}

impl ProxyMetrics {
    pub(crate) fn new(meter: &RedactingMeter) -> Self {
        Self {
            requests: meter.counter(METRIC_REQUESTS),
            upstream_duration: meter.histogram(METRIC_UPSTREAM_DURATION),
        }
    }

    /// Counts one proxied request by its audit `outcome`.
    fn request(&self, outcome: &'static str) {
        self.requests.add(1, &[telemetry_kv("outcome", outcome)]);
    }

    /// Records the time from sending the upstream request to its answer (headers or error), in
    /// seconds.
    fn upstream(&self, outcome: &'static str, started: Instant) {
        self.upstream_duration.record(
            started.elapsed().as_secs_f64(),
            &[telemetry_kv("outcome", outcome)],
        );
    }
}

fn telemetry_kv(key: &'static str, value: &'static str) -> opentelemetry::KeyValue {
    opentelemetry::KeyValue::new(key, value)
}

/// State of the proxy fallback.
#[derive(Clone)]
pub(crate) struct ProxyState {
    pool: PgPool,
    client: reqwest::Client,
    config: BrokerConfig,
    metrics: ProxyMetrics,
}

impl ProxyState {
    pub(crate) fn new(config: BrokerConfig, pool: PgPool, meter: &RedactingMeter) -> Self {
        // No proxy from the environment, no redirects. Static options: building cannot fail.
        let client = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .no_proxy()
            .connect_timeout(CONNECT_TIMEOUT)
            .read_timeout(READ_TIMEOUT)
            .build()
            .expect("static reqwest client options are valid");
        Self {
            pool,
            client,
            config,
            metrics: ProxyMetrics::new(meter),
        }
    }
}

fn json_response(status: StatusCode, body: &'static str) -> Response {
    (status, [(header::CONTENT_TYPE, "application/json")], body).into_response()
}

/// Outcome of `consume_run_token`.
enum Check {
    Ok { run_id: String },
    RejectedLimit { run_id: String },
    RejectedToken,
}

async fn check_token(pool: &PgPool, token: &str) -> Result<Check, sqlx::Error> {
    let hash = hash_token(token);
    let row = sqlx::query_file!("queries/proxy/consume.sql", &hash[..])
        .fetch_one(pool)
        .await?;
    Ok(match (row.outcome.as_str(), row.run_id) {
        ("ok", Some(run_id)) => Check::Ok { run_id },
        ("rejected_limit", Some(run_id)) => Check::RejectedLimit { run_id },
        _ => Check::RejectedToken,
    })
}

/// Appends one audit record. A failure is logged (run id and outcome only).
async fn record(pool: &PgPool, run_id: &str, status: Option<u16>, outcome: &str) {
    let result = sqlx::query_file!(
        "queries/proxy/insert_use_record.sql",
        run_id,
        status.map(i32::from),
        outcome
    )
    .execute(pool)
    .await;
    if result.is_err() {
        tracing::error!(run_id, outcome, "writing the credential use record failed");
    }
}

/// Writes the `pending` record of a credential use before the upstream call. Returns its id, or
/// `None` after logging the failure (run id and outcome only).
async fn begin_use(pool: &PgPool, run_id: &str) -> Option<i32> {
    match sqlx::query_file!("queries/proxy/begin_use.sql", run_id)
        .fetch_one(pool)
        .await
    {
        Ok(row) => Some(row.id),
        Err(_) => {
            tracing::error!(
                run_id,
                outcome = "pending",
                "writing the credential use record failed"
            );
            None
        }
    }
}

/// Sets the final outcome of the `pending` record `id`. A failure is logged (run id and outcome
/// only); the record then stays `pending`.
async fn complete_use(pool: &PgPool, id: i32, run_id: &str, status: Option<u16>, outcome: &str) {
    let result = sqlx::query_file!(
        "queries/proxy/complete_use.sql",
        id,
        status.map(i32::from),
        outcome
    )
    .fetch_one(pool)
    .await;
    if !matches!(result, Ok(row) if row.done) {
        tracing::error!(
            run_id,
            outcome,
            "completing the credential use record failed"
        );
    }
}

/// What a failed upstream call becomes.
#[derive(Debug, PartialEq, Eq)]
enum Failure {
    /// Client request body broke: `400`, record `client_error`.
    ClientBody,
    /// Connect error, connect timeout, or error or timeout before the headers: `502`, record
    /// `upstream_error` without status.
    Upstream,
    /// Error or timeout after the headers: abort the connection, no new record.
    MidStream,
}

/// Classifies a failure of the upstream call. Connect errors and timeouts need no flag: before
/// the headers they are all `Upstream`.
fn classify_failure(client_body_failed: bool, headers_sent: bool) -> Failure {
    if headers_sent {
        Failure::MidStream
    } else if client_body_failed {
        Failure::ClientBody
    } else {
        Failure::Upstream
    }
}

/// Fallback handler: the model proxy.
pub(crate) async fn handle(State(state): State<ProxyState>, req: Request) -> Response {
    let (parts, body) = req.into_parts();

    // 1. Token check.
    let token = header_token(parts.headers.get("x-api-key"));
    let check = match token {
        None => Check::RejectedToken,
        Some(token) => match check_token(&state.pool, token).await {
            Ok(check) => check,
            Err(_) => {
                tracing::error!("run token check failed");
                return json_response(StatusCode::SERVICE_UNAVAILABLE, UNAVAILABLE_BODY);
            }
        },
    };
    // Everything after the token check runs inside the span of the run (FR-016).
    let span = match &check {
        Check::Ok { run_id } | Check::RejectedLimit { run_id } => telemetry::run_span(run_id),
        Check::RejectedToken => tracing::Span::none(),
    };
    proxy(state, parts, body, check).instrument(span).await
}

/// Steps 1b to 4 of the module comment: act on the token check and forward the request.
async fn proxy(
    state: ProxyState,
    parts: axum::http::request::Parts,
    body: Body,
    check: Check,
) -> Response {
    let run_id = match check {
        Check::Ok { run_id } => run_id,
        Check::RejectedLimit { run_id } => {
            tracing::info!(%run_id, outcome = "rejected_limit", "proxy request rejected");
            state.metrics.request("rejected_limit");
            record(&state.pool, &run_id, None, "rejected_limit").await;
            return json_response(StatusCode::FORBIDDEN, REJECTED_BODY);
        }
        Check::RejectedToken => {
            tracing::info!(outcome = "rejected_token", "proxy request rejected");
            state.metrics.request("rejected_token");
            record(&state.pool, UNKNOWN_RUN_ID, None, "rejected_token").await;
            return json_response(StatusCode::FORBIDDEN, REJECTED_BODY);
        }
    };

    // 2. Upstream request.
    let Some(url) = upstream_url(&state.config.upstream_base_url, &parts.uri) else {
        tracing::warn!(%run_id, "request target rejected");
        return json_response(StatusCode::BAD_REQUEST, BAD_REQUEST_BODY);
    };
    let Some(headers) = upstream_headers(
        &parts.headers,
        &state.config.credential,
        state.config.credential_kind,
    ) else {
        tracing::error!(%run_id, "the configured credential is not a valid header value");
        state.metrics.request("upstream_error");
        record(&state.pool, &run_id, None, "upstream_error").await;
        return json_response(StatusCode::BAD_GATEWAY, BAD_GATEWAY_BODY);
    };
    // 3. Audit before use: no record, no upstream call.
    let Some(use_id) = begin_use(&state.pool, &run_id).await else {
        return json_response(StatusCode::SERVICE_UNAVAILABLE, AUDIT_UNAVAILABLE_BODY);
    };
    let mut request = state
        .client
        .request(parts.method.clone(), url)
        .headers(headers);
    // Set when reading the client request body fails: the failure is the client's, not the upstream's.
    let body_failed = Arc::new(AtomicBool::new(false));
    if has_body(&parts.method, &parts.headers) {
        let flag = Arc::clone(&body_failed);
        let stream = body.into_data_stream().inspect(move |chunk| {
            if chunk.is_err() {
                flag.store(true, Ordering::SeqCst);
            }
        });
        request = request.body(reqwest::Body::wrap_stream(stream));
    }

    // 4. Send. The response streams back; the record is completed once the status is known.
    let started = Instant::now();
    let upstream = match request.send().await {
        Ok(upstream) => upstream,
        Err(_) => {
            return match classify_failure(body_failed.load(Ordering::SeqCst), false) {
                Failure::ClientBody => {
                    tracing::warn!(%run_id, outcome = "client_error", "reading the request body failed");
                    state.metrics.request("client_error");
                    state.metrics.upstream("client_error", started);
                    complete_use(&state.pool, use_id, &run_id, None, "client_error").await;
                    json_response(StatusCode::BAD_REQUEST, BAD_REQUEST_BODY)
                }
                _ => {
                    tracing::warn!(%run_id, outcome = "upstream_error", "upstream request failed");
                    state.metrics.request("upstream_error");
                    state.metrics.upstream("upstream_error", started);
                    complete_use(&state.pool, use_id, &run_id, None, "upstream_error").await;
                    json_response(StatusCode::BAD_GATEWAY, BAD_GATEWAY_BODY)
                }
            };
        }
    };
    let status = upstream.status();
    let outcome = if status.is_server_error() {
        "upstream_error"
    } else {
        "forwarded"
    };
    state.metrics.request(outcome);
    state.metrics.upstream(outcome, started);
    tracing::info!(%run_id, outcome, upstream_status = status.as_u16(), "proxy request done");
    complete_use(&state.pool, use_id, &run_id, Some(status.as_u16()), outcome).await;

    let headers = response_headers(upstream.headers());
    // A stream error aborts the client connection (no clean end). The error text is dropped.
    let stream = upstream.bytes_stream().map(move |chunk| {
        chunk.map_err(|_| {
            tracing::warn!(%run_id, outcome, "upstream body broke after the headers");
            std::io::Error::other("upstream body interrupted")
        })
    });
    let mut response = Response::new(Body::from_stream(stream));
    *response.status_mut() = status;
    *response.headers_mut() = headers;
    response
}

/// True if the request carries a body (`content-length` > 0 or `transfer-encoding`).
fn has_body(_method: &Method, headers: &HeaderMap) -> bool {
    if headers.contains_key(header::TRANSFER_ENCODING) {
        return true;
    }
    headers
        .get(header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<u64>().ok())
        .is_some_and(|n| n > 0)
}

/// Joins the base URL with the request path and query. Returns `None` for an absolute-form
/// target, a path with `.`/`..` segments (also percent-encoded), or a result that leaves the base
/// origin or base path.
fn upstream_url(base: &str, uri: &Uri) -> Option<Url> {
    if uri.scheme().is_some() || uri.authority().is_some() {
        return None;
    }
    let path = uri.path();
    if !path.starts_with('/') || path.contains('\\') {
        return None;
    }
    for segment in path.split('/') {
        let lower = segment.to_ascii_lowercase();
        if matches!(
            lower.as_str(),
            "." | ".." | "%2e" | "%2e." | ".%2e" | "%2e%2e"
        ) {
            return None;
        }
    }
    let base_url = Url::parse(base).ok()?;
    let base_path = base_url.path().trim_end_matches('/').to_string();
    let mut joined = base_url.clone();
    joined.set_path(&format!("{base_path}{path}"));
    joined.set_query(uri.query());
    joined.set_fragment(None);
    let same_origin = joined.scheme() == base_url.scheme()
        && joined.host_str() == base_url.host_str()
        && joined.port_or_known_default() == base_url.port_or_known_default();
    let under_base = joined.path().starts_with(&base_path);
    (same_origin && under_base).then_some(joined)
}

/// Names listed in `Connection` are hop-by-hop too.
fn is_hop_by_hop(name: &HeaderName, connection_tokens: &[String]) -> bool {
    HOP_BY_HOP.contains(&name.as_str()) || connection_tokens.iter().any(|t| t == name.as_str())
}

fn connection_tokens(headers: &HeaderMap) -> Vec<String> {
    headers
        .get_all(header::CONNECTION)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(','))
        .map(|t| t.trim().to_ascii_lowercase())
        .filter(|t| !t.is_empty())
        .collect()
}

/// Request headers for the upstream: hop-by-hop headers, `host`, `x-api-key` and `authorization`
/// removed; the credential added by kind. `None` if the credential is not a valid header value.
fn upstream_headers(
    incoming: &HeaderMap,
    credential: &str,
    kind: CredentialKind,
) -> Option<HeaderMap> {
    let tokens = connection_tokens(incoming);
    let mut out = HeaderMap::new();
    for (name, value) in incoming {
        if is_hop_by_hop(name, &tokens)
            || name == header::HOST
            || name == "x-api-key"
            || name == header::AUTHORIZATION
        {
            continue;
        }
        out.append(name.clone(), value.clone());
    }
    match kind {
        CredentialKind::ApiKey => {
            let mut value = HeaderValue::from_str(credential).ok()?;
            value.set_sensitive(true);
            out.insert("x-api-key", value);
        }
        CredentialKind::SubscriptionToken => {
            let mut value = HeaderValue::from_str(&format!("Bearer {credential}")).ok()?;
            value.set_sensitive(true);
            out.insert(header::AUTHORIZATION, value);
        }
    }
    Some(out)
}

/// Response headers for the client: hop-by-hop headers removed, the rest unchanged.
fn response_headers(upstream: &HeaderMap) -> HeaderMap {
    let tokens = connection_tokens(upstream);
    let mut out = HeaderMap::new();
    for (name, value) in upstream {
        if !is_hop_by_hop(name, &tokens) {
            out.append(name.clone(), value.clone());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn uri(s: &str) -> Uri {
        s.parse().expect("uri")
    }

    fn incoming() -> HeaderMap {
        let mut h = HeaderMap::new();
        h.insert("x-api-key", HeaderValue::from_static("rtk_token"));
        h.insert("authorization", HeaderValue::from_static("Bearer sandbox"));
        h.insert("host", HeaderValue::from_static("broker.local"));
        h.insert(
            "connection",
            HeaderValue::from_static("keep-alive, x-private"),
        );
        h.insert("x-private", HeaderValue::from_static("1"));
        h.insert("te", HeaderValue::from_static("trailers"));
        h.insert("anthropic-version", HeaderValue::from_static("2023-06-01"));
        h.insert("content-type", HeaderValue::from_static("application/json"));
        h
    }

    #[test]
    fn api_key_replaces_run_token() {
        let h = upstream_headers(&incoming(), "sk-ant-api03-x", CredentialKind::ApiKey).expect("h");
        assert_eq!(h["x-api-key"], "sk-ant-api03-x");
        assert!(h["x-api-key"].is_sensitive());
        assert!(!h.contains_key("authorization"));
        assert!(!h.contains_key("host"));
        assert!(!h.contains_key("connection"));
        assert!(!h.contains_key("x-private"));
        assert!(!h.contains_key("te"));
        assert_eq!(h["anthropic-version"], "2023-06-01");
        assert_eq!(h["content-type"], "application/json");
    }

    #[test]
    fn subscription_token_uses_bearer() {
        let h = upstream_headers(
            &incoming(),
            "sk-ant-oat01-x",
            CredentialKind::SubscriptionToken,
        )
        .expect("h");
        assert_eq!(h["authorization"], "Bearer sk-ant-oat01-x");
        assert!(h["authorization"].is_sensitive());
        assert!(!h.contains_key("x-api-key"));
        assert_eq!(h["anthropic-version"], "2023-06-01");
    }

    #[test]
    fn invalid_credential_value_is_refused() {
        assert!(upstream_headers(&incoming(), "bad\nvalue", CredentialKind::ApiKey).is_none());
    }

    #[test]
    fn response_drops_hop_by_hop_only() {
        let mut h = HeaderMap::new();
        h.insert("transfer-encoding", HeaderValue::from_static("chunked"));
        h.insert("connection", HeaderValue::from_static("close"));
        h.insert(
            "content-type",
            HeaderValue::from_static("text/event-stream"),
        );
        let out = response_headers(&h);
        assert!(!out.contains_key("transfer-encoding"));
        assert!(!out.contains_key("connection"));
        assert_eq!(out["content-type"], "text/event-stream");
    }

    #[test]
    fn url_keeps_path_and_query() {
        let u =
            upstream_url("http://127.0.0.1:9000", &uri("/v1/messages?beta=true&a=b")).expect("u");
        assert_eq!(
            u.as_str(),
            "http://127.0.0.1:9000/v1/messages?beta=true&a=b"
        );
        let u = upstream_url("https://api.example.com/", &uri("/v1/x")).expect("u");
        assert_eq!(u.as_str(), "https://api.example.com/v1/x");
        let u = upstream_url("https://api.example.com/prefix/", &uri("/v1/x")).expect("u");
        assert_eq!(u.as_str(), "https://api.example.com/prefix/v1/x");
        let u = upstream_url("https://api.example.com", &uri("/")).expect("u");
        assert_eq!(u.as_str(), "https://api.example.com/");
    }

    #[test]
    fn url_refuses_traversal_and_absolute_targets() {
        let base = "https://api.example.com/prefix";
        for bad in [
            "/v1/../admin",
            "/../x",
            "/v1/%2e%2e/x",
            "/v1/%2E%2e/x",
            "/v1/.%2E/x",
            "/v1/./x",
            "http://evil.example/v1",
            "/v1\\x",
        ] {
            let parsed: Result<Uri, _> = bad.parse();
            if let Ok(u) = parsed {
                assert!(upstream_url(base, &u).is_none(), "{bad}");
            }
        }
    }

    #[test]
    fn url_keeps_double_slash_inside_base() {
        // "//evil.example" as a path must not become an authority.
        let u = upstream_url("https://api.example.com", &uri("//evil.example/x"));
        if let Some(u) = u {
            assert_eq!(u.host_str(), Some("api.example.com"));
        }
    }

    #[test]
    fn failure_classification() {
        // Connect error, connect timeout, timeout or error before the headers.
        assert_eq!(classify_failure(false, false), Failure::Upstream);
        // Client request body broke.
        assert_eq!(classify_failure(true, false), Failure::ClientBody);
        // Error or read timeout after the headers: abort, no new record.
        assert_eq!(classify_failure(false, true), Failure::MidStream);
        assert_eq!(classify_failure(true, true), Failure::MidStream);
    }

    #[test]
    fn body_detection() {
        let mut h = HeaderMap::new();
        assert!(!has_body(&Method::GET, &h));
        h.insert("content-length", HeaderValue::from_static("0"));
        assert!(!has_body(&Method::POST, &h));
        h.insert("content-length", HeaderValue::from_static("5"));
        assert!(has_body(&Method::POST, &h));
        let mut t = HeaderMap::new();
        t.insert("transfer-encoding", HeaderValue::from_static("chunked"));
        assert!(has_body(&Method::POST, &t));
    }
}
